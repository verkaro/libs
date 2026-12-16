//! A client with [`More`] on a dummy JACK server of its own (never Warren's): a named output
//! heard, a message out at its frame, the transport moved and read back, and nothing allocated
//! on JACK's thread by any of it. Only with `SUITE_JACK_TEST=1`.
//!
//! The server is `jack_server::Dummy`'s, `keepermoretest-<pid>`, stopped by its own pid.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use jack::{AudioIn, ClientOptions, MidiIn};
use jack_play::{Audio, Batch, Inputs, MIDI_OUT, More, Move, Player, Position};
use jack_server::{Dummy, eventually};

/// The dummy server is `keepermoretest-<pid>`.
const TOOL: &str = "keepermore";
/// Where in its period the player puts its note.
const AT: u32 = 17;

thread_local!(static WATCHED: Cell<bool> = const { Cell::new(false) });
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

struct Counting;

// SAFETY: it's the system's allocator, counting what a watched thread asks of it.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if WATCHED.try_with(Cell::get).unwrap_or(false) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[derive(Default)]
struct Seen {
    rolling: AtomicBool,
    frame: AtomicU32,
    periods: AtomicU32,
    /// What it was told a period can be, and what it was at its first.
    most: AtomicU32,
    first: AtomicU32,
}

/// What it's to do next: sound a note, or move the transport.
#[derive(Clone, Copy)]
enum Do {
    Note,
    Move(Move),
}

struct Drum {
    seen: Arc<Seen>,
    note: bool,
    moving: Option<Move>,
}

impl Player for Drum {
    type In = Do;
    type Out = ();
    fn take(&mut self, d: Do) {
        match d {
            Do::Note => self.note = true,
            Do::Move(m) => self.moving = Some(m),
        }
    }
    fn frames(&mut self, n: u32) {
        self.seen.most.store(n, Ordering::Relaxed);
    }
    fn position(&mut self, at: Position) {
        // Only JACK's thread comes here: from now on it's watched.
        WATCHED.set(true);
        self.seen.rolling.store(at.rolling, Ordering::Relaxed);
        self.seen.frame.store(at.frame, Ordering::Relaxed);
        self.seen.periods.fetch_add(1, Ordering::Release);
    }
    fn period(&mut self, l: &mut [f32], _: &mut [f32]) {
        if self.seen.first.load(Ordering::Relaxed) == 0 {
            self.seen.first.store(l.len() as u32, Ordering::Relaxed);
        }
    }
    fn extra(&mut self, port: usize, out: &mut [f32]) {
        out.fill(0.25 * (port + 1) as f32);
    }
    fn midi_out(&mut self, out: &mut Batch) {
        if std::mem::take(&mut self.note) {
            out.push(0, AT, &[0x99, 36, 100]);
        }
    }
    fn moves(&mut self) -> Option<Move> {
        self.moving.take()
    }
    fn done(&mut self) -> Option<()> {
        None
    }
}

/// The probe's ears: each input's last sample as bits, and the last message's frame and note.
#[derive(Default)]
struct Heard {
    ins: [AtomicU32; 2],
    at: AtomicU32,
    note: AtomicU32,
}

#[test]
fn outputs_midi_out_and_the_transport() {
    if std::env::var_os("SUITE_JACK_TEST").is_none() {
        eprintln!("skipped: set SUITE_JACK_TEST=1 to run it on a dummy JACK server");
        return;
    }
    let name = Dummy::name(TOOL);
    // SAFETY: the only test in this binary, before any thread of ours starts.
    unsafe { std::env::set_var("JACK_DEFAULT_SERVER", &name) };
    let mut jackd = Dummy::start(TOOL);

    let (c, _) =
        jack::Client::new("probe", ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME).unwrap();
    let ins = ["kick", "snare"].map(|n| c.register_port(n, AudioIn::default()).unwrap());
    let midi = c.register_port("midi", MidiIn::default()).unwrap();
    let heard = Arc::new(Heard::default());
    let h = heard.clone();
    let probe = c
        .activate_async(
            (),
            jack::contrib::ClosureProcessHandler::new(move |_, ps| {
                for (port, cell) in ins.iter().zip(&h.ins) {
                    let s = port.as_slice(ps);
                    cell.store(s[s.len() - 1].to_bits(), Ordering::Relaxed);
                }
                for m in midi.iter(ps) {
                    h.at.store(m.time, Ordering::Relaxed);
                    h.note.store(m.bytes[1].into(), Ordering::Release);
                }
                jack::Control::Continue
            }),
        )
        .unwrap();

    let link = |a: &str, b: &str| (a.to_string(), b.to_string());
    let links = BTreeSet::from([
        link("drum:kick", "probe:kick"),
        link("drum:snare", "probe:snare"),
        link(&format!("drum:{MIDI_OUT}"), "probe:midi"),
    ]);
    let more = More { outs: vec!["kick".into(), "snare".into()], midi_out: true, transport: true };
    let seen = Arc::new(Seen::default());
    let s = seen.clone();
    let audio = Audio::jack_more("drum", Inputs::default(), more, links, move |_| Drum {
        seen: s.clone(),
        note: false,
        moving: None,
    });
    let secs = Duration::from_secs;
    let sample = |i: usize| f32::from_bits(heard.ins[i].load(Ordering::Relaxed));
    assert!(eventually(secs(5), || sample(0) == 0.25 && sample(1) == 0.5), "{} {}", sample(0), sample(1));
    assert!(audio.midi_sinks().contains(&"probe:midi".to_string()));
    assert_eq!(seen.most.load(Ordering::Relaxed), seen.first.load(Ordering::Relaxed));
    assert_eq!(seen.most.load(Ordering::Relaxed), audio.period());

    audio.send(Do::Note);
    assert!(eventually(secs(3), || heard.note.load(Ordering::Acquire) == 36), "the note");
    assert_eq!(heard.at.load(Ordering::Relaxed), AT);

    let rolling = || seen.rolling.load(Ordering::Relaxed);
    let frame = || seen.frame.load(Ordering::Relaxed);
    assert!(!rolling());
    audio.send(Do::Move(Move::Locate(96_000)));
    assert!(eventually(secs(3), || frame() == 96_000), "located: {}", frame());
    audio.send(Do::Move(Move::Start));
    assert!(eventually(secs(3), || rolling() && frame() > 96_000), "rolling");
    audio.send(Do::Move(Move::Stop));
    assert!(eventually(secs(3), || !rolling()), "stopped");

    let before = seen.periods.load(Ordering::Acquire);
    assert!(eventually(secs(3), || seen.periods.load(Ordering::Acquire) > before + 20));
    assert_eq!(ALLOCATIONS.load(Ordering::Relaxed), 0, "nothing allocated on JACK's thread");
    audio.stop();
    drop(probe);
    jackd.stop();
}
