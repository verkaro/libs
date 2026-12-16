//! On a dummy JACK server of its own (never Warren's): the timebase taken only when no one has
//! it, what's said read by another client, a seizure noticed, and given up. Only with
//! `SUITE_JACK_TEST=1`.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use jack::{ClientOptions, TransportState};
use jack_play::{Audio, Bbt, Inputs, More, Player, Position};
use jack_server::{Dummy, eventually};

/// The dummy server is `jackplaytb-<pid>`.
const TOOL: &str = "jackplaytb";

#[derive(Default)]
struct Seen {
    mastering: AtomicU32,
    bar: AtomicU32,
}

/// Says the bar is a thousand frames.
struct Ruled(Arc<Seen>);

impl Player for Ruled {
    type In = ();
    type Out = ();
    fn take(&mut self, (): ()) {}
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {}
    fn done(&mut self) -> Option<()> {
        None
    }
    fn position(&mut self, at: Position) {
        self.0.bar.store(at.bbt.map_or(0, |b| b.bar), Ordering::Release);
    }
    fn mastering(&mut self, on: bool) {
        self.0.mastering.store(on.into(), Ordering::Release);
    }
    fn bbt(&mut self, frame: u32) -> Option<Bbt> {
        Some(Bbt {
            bar: frame / 1000 + 1,
            beat: 1,
            tick: 0,
            ticks_per_beat: 960.0,
            beats_per_bar: 4.0,
            beat_type: 4.0,
            bpm: 120.0,
            bar_start_tick: f64::from(frame / 1000) * 3840.0,
        })
    }
}

/// Another master, saying nothing.
struct Silent;

impl jack_client::Ruler for Silent {
    fn bbt(&self, _: u32) -> Option<Bbt> {
        None
    }
}

#[test]
fn the_timebase() {
    if std::env::var_os("SUITE_JACK_TEST").is_none() {
        eprintln!("skipped: set SUITE_JACK_TEST=1 to run it on a dummy JACK server");
        return;
    }
    let name = Dummy::name(TOOL);
    // SAFETY: the only test in this binary, before any thread of ours starts.
    unsafe { std::env::set_var("JACK_DEFAULT_SERVER", &name) };
    let mut jackd = Dummy::start(TOOL);
    let (other, _) = jack::Client::new("other", ClientOptions::NO_START_SERVER).unwrap();
    let other = other.activate_async((), ()).unwrap();
    let silent: &'static Silent = Box::leak(Box::new(Silent));
    let seen = Arc::new(Seen::default());
    let s = seen.clone();
    let more = More { transport: true, ..More::default() };
    let audio =
        Audio::jack_more("ruler", Inputs::default(), more, BTreeSet::new(), move |_| Ruled(s.clone()));
    let secs = Duration::from_secs;
    let master = || audio.status().master.load(Ordering::Acquire);
    assert!(eventually(secs(5), || audio.attached()));

    // Another has it: ours isn't taken.
    // SAFETY: the ruler is leaked.
    assert!(unsafe { jack_client::take_timebase(other.as_client(), silent) }.unwrap());
    assert!(!audio.timebase(true));
    assert!(!master());
    jack_client::release_timebase(other.as_client());

    assert!(audio.timebase(true));
    assert!(master());
    let transport = other.as_client().transport();
    transport.start().unwrap();
    let bar = || transport.query().unwrap().pos.bbt().map_or(0, |b| b.bar);
    assert!(eventually(secs(3), || bar() > 3), "read by another: {}", bar());
    let at = transport.query().unwrap();
    assert_eq!(at.state, TransportState::Rolling);
    assert_eq!(at.pos.bbt().unwrap().bar, at.pos.frame() as usize / 1000 + 1, "of its own frame");
    // The player hears its own word, knowing it's its own.
    assert!(eventually(secs(3), || seen.mastering.load(Ordering::Acquire) == 1));
    assert!(eventually(secs(3), || seen.bar.load(Ordering::Acquire) > 0));

    // Given up.
    assert!(audio.timebase(false));
    assert!(!master());
    assert!(eventually(secs(3), || bar() == 0), "no one says");

    // Taken back, then seized without asking: noticed.
    assert!(audio.timebase(true));
    // SAFETY: as before, but not on condition: `jack_client` won't, so the call itself.
    unsafe {
        unsafe extern "C" fn nothing(
            _: jack_sys::jack_transport_state_t,
            _: jack_sys::jack_nframes_t,
            _: *mut jack_sys::jack_position_t,
            _: std::ffi::c_int,
            _: *mut std::ffi::c_void,
        ) {
        }
        let c = other.as_client().raw();
        assert_eq!(jack_sys::jack_set_timebase_callback(c, 0, Some(nothing), std::ptr::null_mut()), 0);
    }
    assert!(eventually(secs(3), || !master()), "seized");
    assert!(eventually(secs(3), || seen.mastering.load(Ordering::Acquire) == 0));
    transport.stop().unwrap();
    audio.stop();
    drop(other);
    jackd.stop();
}
