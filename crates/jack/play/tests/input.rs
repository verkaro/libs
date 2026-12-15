//! The audio input through the keeper on a dummy JACK server of its own (never Warren's):
//! nothing handed over until something's plugged in, then what it sends, then nothing again.
//! Only with `SUITE_JACK_TEST=1`.
//!
//! The server is `jack_server::Dummy`'s, `keeperintest-<pid>`, stopped by its own pid.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use jack::{AudioOut, ClientOptions};
use jack_play::{AUDIO_IN, Audio, Player};
use jack_server::{Dummy, eventually};

/// The dummy server is `keeperintest-<pid>`.
const TOOL: &str = "keeperin";
/// The level the source holds.
const LEVEL: f32 = 0.25;

/// What the last period's input was: its first sample's bits, or `UNPLUGGED`.
const UNPLUGGED: u32 = u32::MAX;

struct Ear(Arc<AtomicU32>);

impl Player for Ear {
    type In = ();
    type Out = ();
    const AUDIO_IN: bool = true;
    fn take(&mut self, _: ()) {}
    fn input(&mut self, input: Option<&[f32]>) {
        let heard = input.map_or(UNPLUGGED, |x| x.first().copied().unwrap_or(0.0).to_bits());
        self.0.store(heard, Ordering::Release);
    }
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {}
    fn done(&mut self) -> Option<()> {
        None
    }
}

#[test]
fn the_input_is_heard_when_its_plugged_in() {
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
    let mut out = c.register_port("out", AudioOut::default()).unwrap();
    let source = c
        .activate_async(
            (),
            jack::contrib::ClosureProcessHandler::new(move |_, ps| {
                out.as_mut_slice(ps).fill(LEVEL);
                jack::Control::Continue
            }),
        )
        .unwrap();

    let heard = Arc::new(AtomicU32::new(0));
    let h = heard.clone();
    let audio = Audio::jack("ear", BTreeSet::new(), move |_| Ear(h.clone()));
    let secs = Duration::from_secs;
    let is = |v: u32| heard.load(Ordering::Acquire) == v;
    assert!(eventually(secs(5), || audio.attached() && is(UNPLUGGED)), "attached, unplugged");
    assert!(eventually(secs(3), || audio.audio_sources().contains(&"source:out".to_string())));
    assert!(!audio.audio_sources().iter().any(|p| p.starts_with("ear:")));

    audio.want(BTreeSet::from([("source:out".to_string(), format!("ear:{AUDIO_IN}"))]));
    assert!(eventually(secs(3), || audio.fed() && is(LEVEL.to_bits())), "heard");
    audio.want(BTreeSet::new());
    assert!(eventually(secs(3), || !audio.fed() && is(UNPLUGGED)), "unplugged again");
    audio.stop();
    drop(source);
    jackd.stop();
}
