//! MIDI through the keeper on a dummy JACK server of its own (never Warren's): a source
//! connected to the player's input, its messages arriving at their frames, and the connection
//! cut. Only with `SUITE_JACK_TEST=1`.
//!
//! The server is `jack_server::Dummy`'s, `keepermiditest-<pid>`, stopped by its own pid.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jack::{ClientOptions, MidiOut, RawMidi};
use jack_play::{Audio, Batch, Inputs, MIDI_IN, Player};
use jack_server::{Dummy, eventually};

/// The dummy server is `keepermiditest-<pid>`.
const TOOL: &str = "keepermidi";
/// Where in its period the source puts its note.
const AT: u32 = 17;

/// What's arrived: each message's frame and bytes.
type Heard = Arc<Mutex<Vec<(u32, Vec<u8>)>>>;

/// Keeps what arrives. It allocates, as only a test's player may.
struct Ear(Heard);

impl Player for Ear {
    type In = ();
    type Out = ();
    fn take(&mut self, _: ()) {}
    fn midi(&mut self, events: &Batch) {
        for e in events.iter() {
            self.0.lock().unwrap().push((e.frame, e.bytes.to_vec()));
        }
    }
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {}
    fn done(&mut self) -> Option<()> {
        None
    }
}

#[test]
fn midi_arrives_at_its_frame() {
    if std::env::var_os("SUITE_JACK_TEST").is_none() {
        eprintln!("skipped: set SUITE_JACK_TEST=1 to run it on a dummy JACK server");
        return;
    }
    let name = Dummy::name(TOOL);
    // SAFETY: the only test in this binary, before any thread of ours starts.
    unsafe { std::env::set_var("JACK_DEFAULT_SERVER", &name) };
    let mut jackd = Dummy::start(TOOL);

    let (c, _) =
        jack::Client::new("source", ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME).unwrap();
    let mut out = c.register_port("out", MidiOut::default()).unwrap();
    let send = Arc::new(AtomicBool::new(false));
    let asked = send.clone();
    let source = c
        .activate_async(
            (),
            jack::contrib::ClosureProcessHandler::new(move |_, ps| {
                // A writer clears the buffer, so there's one every period.
                let mut w = out.writer(ps);
                if asked.swap(false, Ordering::AcqRel) {
                    w.write(&RawMidi { time: AT, bytes: &[0x90, 60, 100] }).unwrap();
                }
                jack::Control::Continue
            }),
        )
        .unwrap();

    let heard = Heard::default();
    let h = heard.clone();
    let link = ("source:out".to_string(), format!("ear:{MIDI_IN}"));
    let audio =
        Audio::jack_with("ear", Inputs { midi: true }, BTreeSet::from([link]), move |_| Ear(h.clone()));
    let secs = Duration::from_secs;
    assert!(eventually(secs(5), || audio.attached()), "attached");
    let connected = || {
        let Ok((c, _)) = jack::Client::new("look", ClientOptions::NO_START_SERVER) else { return false };
        c.port_by_name("source:out").is_some_and(|p| p.is_connected_to("ear:midi_in").unwrap_or(false))
    };
    assert!(eventually(secs(3), connected), "connected");
    assert!(eventually(secs(3), || audio.midi_sources().contains(&"source:out".to_string())));
    assert!(!audio.midi_sources().iter().any(|p| p.starts_with("ear:")));

    send.store(true, Ordering::Release);
    assert!(eventually(secs(3), || !heard.lock().unwrap().is_empty()), "heard");
    assert_eq!(*heard.lock().unwrap(), [(AT, vec![0x90, 60, 100])]);

    audio.want(BTreeSet::new());
    assert!(eventually(secs(3), || !connected()), "cut");
    audio.stop();
    drop(source);
    jackd.stop();
}
