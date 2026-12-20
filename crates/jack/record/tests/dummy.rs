//! The capture on a dummy JACK server of its own (never Warren's), with a client playing a
//! counter into it: two channels, and eight (2026-12-20, moldymike). Only with `SUITE_JACK_TEST=1`. The server is
//! `jack_server::Dummy`'s, `capturetest-<pid>`, stopped by its own pid.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use jack::{AudioOut, ClientOptions};
use jack_record::{Capture, Chunk, links, links_for};
use jack_server::{Dummy, eventually};

/// The dummy server is `capturetest-<pid>` (`jack_server::Dummy`).
const TOOL: &str = "capture";

/// The tests set one process-wide environment variable: one at a time.
static ONE: Mutex<()> = Mutex::new(());

type Process = Box<dyn FnMut(&jack::Client, &jack::ProcessScope) -> jack::Control + Send>;
type Source = jack::AsyncClient<(), jack::contrib::ClosureProcessHandler<(), Process>>;

const STEP: f32 = 1.0 / 16_777_216.0;

/// A client `src` playing a counter: left n / 2^24, right its negative, n from 1, one more a
/// frame, exact in a float.
fn source() -> Source {
    let (c, _) =
        jack::Client::new("src", ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME).unwrap();
    let mut outs = [
        c.register_port("out_L", AudioOut::default()).unwrap(),
        c.register_port("out_R", AudioOut::default()).unwrap(),
    ];
    let n = Arc::new(AtomicU64::new(1));
    let cb: Process = Box::new(move |_, ps| {
        let base = n.fetch_add(ps.n_frames() as u64, Ordering::Relaxed);
        let [l, r] = &mut outs;
        for (i, (a, b)) in l.as_mut_slice(ps).iter_mut().zip(r.as_mut_slice(ps)).enumerate() {
            let v = (base + i as u64) as f32 * STEP;
            *a = v;
            *b = -v;
        }
        jack::Control::Continue
    });
    c.activate_async((), jack::contrib::ClosureProcessHandler::new(cb)).unwrap()
}

fn want() -> std::collections::BTreeSet<(String, String)> {
    links("cap", &["src:out_L".to_string()], &["src:out_R".to_string()])
}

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

/// Reads for `secs`, returning every frame, and what came that wasn't frames.
fn read_for(c: &mut Capture, secs: f64) -> (Vec<f32>, Vec<f32>, Vec<Chunk>) {
    let (mut l, mut r, mut other) = (vec![], vec![], vec![]);
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < secs {
        match c.read(&mut l, &mut r, 4096) {
            Chunk::Frames(_) => {}
            o => other.push(o),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    (l, r, other)
}

/// The frames from the first one both sides carry (the two connections are made one after the
/// other), each one step past the last, both sides.
fn assert_consecutive(l: &[f32], r: &[f32]) -> usize {
    let first =
        l.iter().zip(r).position(|(a, b)| *a != 0.0 && *b != 0.0).expect("the source's frames arrived");
    let l = &l[first..];
    let r = &r[first..];
    for i in 1..l.len() {
        assert_eq!(l[i] - l[i - 1], STEP, "left, frame {i}");
        assert_eq!(r[i] - r[i - 1], -STEP, "right, frame {i}");
    }
    l.len()
}

#[test]
fn dummy_ramp() {
    with_server(|_jackd| {
        let src = source();
        let mut c = Capture::jack("cap", want(), 2.0);
        assert!(eventually(Duration::from_secs(5), || c.status().attached.load(Ordering::Acquire)));
        assert_eq!(c.status().rate.load(Ordering::Relaxed), 48_000);
        let (l, r, _) = read_for(&mut c, 2.5);
        let n = assert_consecutive(&l, &r);
        assert!(n > 48_000, "two seconds read: {n}");
        c.stop();
        drop(src);
    });
}

#[test]
fn dummy_gap() {
    with_server(|_jackd| {
        let src = source();
        let mut c = Capture::jack("cap", want(), 0.5);
        assert!(eventually(Duration::from_secs(5), || c.status().attached.load(Ordering::Acquire)));
        // Not read for longer than the ring holds.
        std::thread::sleep(Duration::from_millis(1500));
        assert!(c.status().dropped.load(Ordering::Relaxed) > 0, "frames were dropped");
        let (mut l, mut r) = (vec![], vec![]);
        assert_eq!(c.read(&mut l, &mut r, 4096), Chunk::Gap, "the loss, once, first");
        assert!(l.is_empty());
        let (l, r, other) = read_for(&mut c, 1.0);
        assert!(other.is_empty(), "no second gap: {other:?}");
        assert!(assert_consecutive(&l, &r) > 24_000);
        c.stop();
        drop(src);
    });
}

#[test]
fn dummy_reattach() {
    with_server(|jackd| {
        let src = source();
        let mut c = Capture::jack("cap", want(), 2.0);
        assert!(eventually(Duration::from_secs(5), || c.status().attached.load(Ordering::Acquire)));
        let (l, r, _) = read_for(&mut c, 0.5);
        assert!(assert_consecutive(&l, &r) > 10_000);

        // The server stops under it: Away, once what was in the ring has been read.
        jackd.as_mut().unwrap().stop();
        assert!(
            eventually(Duration::from_secs(5), || !c.status().attached.load(Ordering::Acquire)),
            "noticed"
        );
        // The source went with the server: closing it would wait on a server that's gone.
        std::mem::forget(src);
        let (mut l, mut r) = (vec![], vec![]);
        assert!(eventually(Duration::from_secs(3), || c.read(&mut l, &mut r, 4096) == Chunk::Away), "Away");

        *jackd = Some(Dummy::start(TOOL));
        let src = source();
        assert!(
            eventually(Duration::from_secs(5), || c.status().attached.load(Ordering::Acquire)),
            "reattached"
        );
        assert_eq!(c.status().session.load(Ordering::Relaxed), 2);
        // The new ring: a Gap first, then frames that follow one another.
        let (mut l, mut r) = (vec![], vec![]);
        let mut first = None;
        assert!(eventually(Duration::from_secs(3), || {
            let o = c.read(&mut l, &mut r, 4096);
            if first.is_none() && o != Chunk::Away && o != Chunk::Frames(0) {
                first = Some(o);
            }
            first.is_some()
        }));
        assert_eq!(first, Some(Chunk::Gap));
        let (l, r, other) = read_for(&mut c, 1.0);
        assert!(other.is_empty(), "{other:?}");
        assert!(assert_consecutive(&l, &r) > 24_000);
        c.stop();
        drop(src);
    });
}

#[test]
fn dummy_sources() {
    with_server(|_jackd| {
        let src = source();
        let found = jack_record::sources().unwrap();
        assert!(found.contains(&"system:capture_1".to_string()), "{found:?}");
        assert!(found.contains(&"src:out_L".to_string()) && found.contains(&"src:out_R".to_string()));
        assert!(!found.iter().any(|p| p.ends_with(":in_L")), "inputs aren't sources");
        let physical = found.iter().position(|p| p.starts_with("system:")).unwrap();
        let ours = found.iter().position(|p| p.starts_with("src:")).unwrap();
        assert!(physical < ours, "the sound card's first");
        drop(src);
    });
}

/// Eight channels, the most moldymike's rig has.
const EIGHT: usize = 8;

/// A client `src8` playing a counter on eight outputs: output `c` at frame `n` is
/// (8n + c) / 2^24, n from 1, so every sample says which frame and which channel it is.
fn source_eight() -> Source {
    let (c, _) =
        jack::Client::new("src8", ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME).unwrap();
    let mut outs: Vec<_> =
        (1..=EIGHT).map(|i| c.register_port(&format!("out_{i}"), AudioOut::default()).unwrap()).collect();
    let n = Arc::new(AtomicU64::new(1));
    let cb: Process = Box::new(move |_, ps| {
        let base = n.fetch_add(ps.n_frames() as u64, Ordering::Relaxed);
        for (ch, out) in outs.iter_mut().enumerate() {
            for (i, v) in out.as_mut_slice(ps).iter_mut().enumerate() {
                *v = ((base + i as u64) * EIGHT as u64 + ch as u64) as f32 * STEP;
            }
        }
        jack::Control::Continue
    });
    c.activate_async((), jack::contrib::ClosureProcessHandler::new(cb)).unwrap()
}

fn eight_inputs() -> Vec<String> {
    (1..=EIGHT).map(|i| format!("mic_{i}")).collect()
}

fn want_eight() -> std::collections::BTreeSet<(String, String)> {
    let from: Vec<[String; 1]> = (1..=EIGHT).map(|i| [format!("src8:out_{i}")]).collect();
    let from: Vec<&[String]> = from.iter().map(|f| &f[..]).collect();
    links_for("cap8", &eight_inputs(), &from)
}

/// Reads for `secs`, returning every channel's frames, and what came that wasn't frames.
fn read_eight_for(c: &mut Capture, secs: f64) -> (Vec<Vec<f32>>, Vec<Chunk>) {
    let (mut chans, mut other) = (vec![Vec::new(); EIGHT], vec![]);
    let start = Instant::now();
    while start.elapsed().as_secs_f64() < secs {
        match c.read_into(&mut chans, 4096) {
            Chunk::Frames(_) => {}
            o => other.push(o),
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    (chans, other)
}

/// From the first frame every channel carries (the connections are made one after the other):
/// each channel one frame past its last, and each frame's channels the same frame. Returns how
/// many frames that was.
fn assert_frame_exact(chans: &[Vec<f32>]) -> usize {
    let len = chans[0].len();
    assert!(chans.iter().all(|c| c.len() == len), "every channel as long");
    let first =
        (0..len).position(|i| chans.iter().all(|c| c[i] != 0.0)).expect("the source's frames arrived");
    for i in first..len {
        for (ch, c) in chans.iter().enumerate() {
            assert_eq!(c[i] - chans[0][i], ch as f32 * STEP, "channel {ch} against the first, frame {i}");
            if i > first {
                assert_eq!(c[i] - c[i - 1], EIGHT as f32 * STEP, "channel {ch}, frame {i}");
            }
        }
    }
    len - first
}

#[test]
fn dummy_eight_ramp() {
    with_server(|_jackd| {
        let src = source_eight();
        // A ring that isn't a whole number of periods (512), so periods are split at its end.
        let mut c = Capture::inputs("cap8", &eight_inputs(), want_eight(), 1.01).unwrap();
        assert!(eventually(Duration::from_secs(5), || c.status().attached.load(Ordering::Acquire)));
        let (chans, other) = read_eight_for(&mut c, 2.5);
        assert_eq!(other, [Chunk::Gap], "the new ring, once, and nothing lost after");
        let n = assert_frame_exact(&chans);
        assert!(n > 48_000, "two seconds read: {n}");
        assert_eq!(c.status().dropped.load(Ordering::Relaxed), 0);
        c.stop();
        drop(src);
    });
}

#[test]
fn dummy_eight_gap() {
    with_server(|_jackd| {
        let src = source_eight();
        let mut c = Capture::inputs("cap8", &eight_inputs(), want_eight(), 0.5).unwrap();
        assert!(eventually(Duration::from_secs(5), || c.status().attached.load(Ordering::Acquire)));
        std::thread::sleep(Duration::from_millis(1500));
        assert!(c.status().dropped.load(Ordering::Relaxed) > 0, "frames were dropped");
        let mut chans = vec![Vec::new(); EIGHT];
        assert_eq!(c.read_into(&mut chans, 4096), Chunk::Gap, "the loss, once, first");
        assert!(chans.iter().all(Vec::is_empty));
        let (chans, other) = read_eight_for(&mut c, 1.0);
        assert!(other.is_empty(), "no second gap: {other:?}");
        assert!(assert_frame_exact(&chans) > 24_000);
        c.stop();
        drop(src);
    });
}
