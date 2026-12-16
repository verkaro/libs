//! The client on a dummy JACK server of its own (never Warren's), with a client on the other
//! side of it. Only with `SUITE_JACK_TEST=1`. The server is `jack_server::Dummy`'s,
//! `miditest-<pid>`, stopped by its own pid.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use core_midi::{Batch, msg};
use jack::{ClientOptions, MidiIn, MidiOut, RawMidi};
use jack_midi::{Client, Period, Process, Transport};
use jack_server::{Dummy, eventually};

/// The dummy server is `miditest-<pid>` (`jack_server::Dummy`).
const TOOL: &str = "midi";

/// The tests set one process-wide environment variable: one at a time.
static ONE: Mutex<()> = Mutex::new(());

/// With a dummy server running, `f` on it. Skipped without `SUITE_JACK_TEST`.
fn with_server(f: impl FnOnce(&mut Option<Dummy>)) {
    if std::env::var_os("SUITE_JACK_TEST").is_none() {
        eprintln!("skipped: set SUITE_JACK_TEST=1 to run it on a dummy JACK server");
        return;
    }
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let name = Dummy::name(TOOL);
    // SAFETY: serialised by ONE; the harness's other threads are idle.
    unsafe { std::env::set_var("JACK_DEFAULT_SERVER", &name) };
    let mut jackd = Some(Dummy::start(TOOL));
    f(&mut jackd);
}

/// What arrived: the frame in its period, and its bytes.
type Heard = (u32, Vec<u8>);

/// Sends back on output 0, at the same frame, what came in. Allocates, as a test may.
struct Echo(Sender<(u64, Heard)>);

impl Process for Echo {
    fn process(&mut self, period: Period, input: &Batch, output: &mut Batch) {
        for e in input.iter() {
            output.push(0, e.frame, e.bytes);
            let _ = self.0.send((period.start + u64::from(e.frame), (e.frame, e.bytes.to_vec())));
        }
    }
}

/// The notes the far side sends in one period, at these frames.
const BURST: [(u32, u8); 4] = [(0, 60), (1, 61), (100, 62), (511, 63)];

type FarProcess = Box<dyn FnMut(&jack::Client, &jack::ProcessScope) -> jack::Control + Send>;
type Far = jack::AsyncClient<(), jack::contrib::ClosureProcessHandler<(), FarProcess>>;

/// A client `far` that sends [`BURST`] once, when told, and reports what comes back with the
/// JACK time it came.
fn far(go: Receiver<()>, sent: Sender<u32>, heard: Sender<(u32, Heard)>) -> Far {
    let (c, _) =
        jack::Client::new("far", ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME).unwrap();
    let mut out = c.register_port("out", MidiOut::default()).unwrap();
    let inp = c.register_port("in", MidiIn::default()).unwrap();
    let cb: FarProcess = Box::new(move |_, ps| {
        for m in inp.iter(ps) {
            let _ = heard.send((ps.last_frame_time().wrapping_add(m.time), (m.time, m.bytes.to_vec())));
        }
        let mut w = out.writer(ps);
        if go.try_recv().is_ok() {
            for (time, key) in BURST {
                w.write(&RawMidi { time, bytes: &msg::note_on(0, key, 100) }).unwrap();
            }
            let _ = sent.send(ps.last_frame_time());
        }
        jack::Control::Continue
    });
    c.activate_async((), jack::contrib::ClosureProcessHandler::new(cb)).unwrap()
}

fn links() -> BTreeSet<(String, String)> {
    [("far:out", "mid:in"), ("mid:out", "far:in")].map(|(a, b)| (a.to_string(), b.to_string())).into()
}

fn connected(far: &Far) -> bool {
    let is = |a: &str, b: &str| {
        far.as_client().port_by_name(a).is_some_and(|p| p.is_connected_to(b).unwrap_or(false))
    };
    links().iter().all(|(a, b)| is(a, b))
}

#[test]
fn dummy_frames_kept_both_ways() {
    with_server(|_jackd| {
        let (go_tx, go) = channel();
        let (sent_tx, sent) = channel();
        let (heard_tx, heard) = channel();
        let far = far(go, sent_tx, heard_tx);
        let (mid_tx, mid) = channel();
        let mid_tx = Arc::new(mid_tx);
        let c = Client::jack("mid", &["in"], &["out"], links(), move |rate| {
            assert_eq!(rate, 48_000);
            Echo((*mid_tx).clone())
        });
        assert!(eventually(Duration::from_secs(5), || connected(&far)), "connected as asked");
        std::thread::sleep(Duration::from_millis(100));
        go_tx.send(()).unwrap();
        let wait = Duration::from_secs(5);
        let sent_at = sent.recv_timeout(wait).unwrap();
        let back: Vec<_> = (0..BURST.len()).map(|_| heard.recv_timeout(wait).unwrap()).collect();
        let got: Vec<_> = (0..BURST.len()).map(|_| mid.recv_timeout(wait).unwrap()).collect();
        // Each arrives at the frame it was sent at, its distance from the others kept.
        for (((frame, key), (at, heard)), (mid_at, mid_heard)) in BURST.iter().zip(&back).zip(&got) {
            let note = (*frame, msg::note_on(0, *key, 100).to_vec());
            assert_eq!(*mid_heard, note);
            assert_eq!(*heard, note);
            assert_eq!(mid_at - got[0].0, u64::from(*frame));
            assert_eq!(at.wrapping_sub(back[0].0), *frame);
        }
        // A loop through two clients costs a whole number of periods, two at most.
        let delay = back[0].0.wrapping_sub(sent_at);
        assert!(delay % 512 == 0 && delay <= 1024, "{delay}");
        assert_eq!(c.status().lost.load(Ordering::Relaxed), 0);
        c.stop();
        drop(far);
    });
}

/// Pushes its events once, latest first, one past the period and one to a port not there.
struct Jumbled {
    done: bool,
}

impl Process for Jumbled {
    fn process(&mut self, _: Period, input: &Batch, output: &mut Batch) {
        // Waits to be told, by a message in.
        if self.done || input.is_empty() {
            return;
        }
        self.done = true;
        for (frame, key) in [(9999, 4), (300, 3), (200, 2), (10, 1)] {
            output.push(0, frame, &msg::note_on(0, key, 1));
        }
        output.push(5, 0, &msg::note_on(0, 9, 1));
    }
}

#[test]
fn dummy_order_and_what_cannot_go() {
    with_server(|_jackd| {
        let (go_tx, go) = channel();
        let (sent_tx, _sent) = channel();
        let (heard_tx, heard) = channel();
        let far = far(go, sent_tx, heard_tx);
        let c = Client::jack("mid", &["in"], &["out"], links(), |_| Jumbled { done: false });
        assert!(eventually(Duration::from_secs(5), || connected(&far)));
        go_tx.send(()).unwrap();
        let got: Vec<_> = (0..4).map(|_| heard.recv_timeout(Duration::from_secs(5)).unwrap().1).collect();
        let want: Vec<_> =
            [(10, 1), (200, 2), (300, 3), (511, 4)].map(|(f, k)| (f, msg::note_on(0, k, 1).to_vec())).into();
        assert_eq!(got, want);
        assert!(eventually(Duration::from_secs(1), || c.status().lost.load(Ordering::Relaxed) == 1));
        c.stop();
        drop(far);
    });
}

#[test]
fn dummy_nothing_connected_unasked_and_reattached() {
    with_server(|jackd| {
        let (tx, _rx) = channel();
        let c = Client::jack("mid", &["in"], &["a", "b"], BTreeSet::new(), move |_| Echo(tx.clone()));
        let attached = || c.status().attached.load(Ordering::Acquire);
        assert!(eventually(Duration::from_secs(5), attached));
        let has = |list: Vec<String>, port: &str| list.iter().any(|p| p == port);
        assert!(eventually(Duration::from_secs(2), || has(c.ports().sources, "mid:a")));
        assert!(has(c.ports().sinks, "mid:in") && !has(c.ports().sinks, "mid:a"));
        {
            let (look, _) = jack::Client::new("look", ClientOptions::NO_START_SERVER).unwrap();
            for port in ["mid:in", "mid:a", "mid:b"] {
                let p = look.port_by_name(port).unwrap_or_else(|| panic!("{port}"));
                assert_eq!(p.connected_count().unwrap(), 0, "{port}");
            }
        }
        jackd.as_mut().unwrap().stop();
        assert!(eventually(Duration::from_secs(5), || !attached()), "noticed");
        *jackd = Some(Dummy::start(TOOL));
        assert!(eventually(Duration::from_secs(5), attached), "reattached");
        assert_eq!(c.status().session.load(Ordering::Relaxed), 2);
        c.stop();
    });
}

/// Passes on where the transport is, with the period it was said for.
struct Reader(Sender<(Transport, Period)>, Transport);

impl Process for Reader {
    fn transport(&mut self, t: Transport) {
        self.1 = t;
    }
    fn process(&mut self, period: Period, _: &Batch, _: &mut Batch) {
        let _ = self.0.send((self.1, period));
    }
}

/// The transport is read at each period's first frame: where it was put, then on by exactly a
/// period at a time, then held.
#[test]
fn dummy_transport_read_each_period() {
    with_server(|_jackd| {
        let (tx, rx) = channel();
        let c =
            Client::jack("mid", &[], &[], BTreeSet::new(), move |_| Reader(tx.clone(), Transport::default()));
        // Another client moves it: this one never does.
        let (dj, _) = jack::Client::new("dj", ClientOptions::NO_START_SERVER).unwrap();
        let dj = dj.activate_async((), ()).unwrap();
        let wait = Duration::from_secs(5);
        let until = |want: &dyn Fn(Transport) -> bool| loop {
            let got = rx.recv_timeout(wait).expect("a period");
            if want(got.0) {
                return got;
            }
        };
        assert!(!until(&|_| true).0.rolling);
        dj.as_client().transport().locate(96_000).unwrap();
        until(&|t| t.frame == 96_000);
        dj.as_client().transport().start().unwrap();
        let (mut last, mut period) = until(&|t| t.rolling);
        assert_eq!(last.frame, 96_000, "nothing missed of the start");
        for _ in 0..50 {
            let (t, p) = rx.recv_timeout(wait).unwrap();
            assert_eq!((t.rolling, t.frame), (true, last.frame + period.frames));
            (last, period) = (t, p);
        }
        // Moved as it rolls, it waits there a period, and never stops.
        dj.as_client().transport().locate(960_000).unwrap();
        assert_eq!(until(&|t| !t.rolling).0, Transport { rolling: false, starting: true, frame: 960_000 });
        assert_eq!(until(&|t| !t.starting).0, Transport { rolling: true, starting: false, frame: 960_000 });
        dj.as_client().transport().stop().unwrap();
        let held = until(&|t| !t.rolling).0;
        assert!(!held.starting);
        assert_eq!(rx.recv_timeout(wait).unwrap().0, held);
        c.stop();
        drop(dj);
    });
}
