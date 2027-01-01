use super::*;
use rec_deck::{Config as DeckConfig, Deck};
use rec_protocol::{Command, Engine, Mode, Role};

fn deck(mut a: SimAudio, log: Option<Arc<Log>>) -> Deck<SimAudio> {
    let takes = a.record_demo();
    let c =
        DeckConfig { tracks: a.tracks(), rate: a.rate(), takes, current: 1, log, ..DeckConfig::default() };
    let d = Deck::new(c, a);
    d.connect(Role::Deck).unwrap();
    d
}

fn run(d: &Deck<SimAudio>, blocks: usize) {
    for _ in 0..blocks {
        d.advance(480);
    }
}

fn mode(d: &Deck<SimAudio>, mode: Mode) {
    d.command(Command::Transport { mode }).unwrap();
}

#[test]
fn voices() {
    assert_eq!(
        (voice_of("sim:capture_3", 0), voice_of("system:capture_3", 5), voice_of("sim:capture_0", 1)),
        (2, 5, 1)
    );
    assert_eq!(inputs(2), ["sim:capture_1", "sim:capture_2"]);
}

/// The takes the conformance scripts start from: their lengths and marks are figures the scripts
/// know, so they don't move.
#[test]
fn the_demos_takes_are_what_the_scripts_expect() {
    let takes = demo(32, 48000, 480, &Band { bpm: 118.0, seed: 1 });
    let lengths: Vec<i64> = takes.iter().map(|t| t.length).collect();
    assert_eq!(lengths, [5_172_480, 2_880_000, 0]);
    assert_eq!(takes[0].marks.len(), SECTIONS);
    // A mark at each section's first bar.
    let bar = 4.0 * 60.0 / 118.0 * 48000.0;
    let bars = [0.0, 4.0, 12.0, 20.0, 28.0, 36.0, 40.0, 48.0];
    assert_eq!(takes[0].marks, bars.map(|b| (b * bar) as i64));
    let recorded = |t: &Take| t.recorded.iter().filter(|&&r| r).count();
    assert_eq!((recorded(&takes[0]), recorded(&takes[1])), (24, 8));
    assert_eq!(takes[0].recorded.len(), 32, "every track is told of");
}

/// The demo plays back as the band played it, and what's recorded over an empty take does too; a
/// track with nothing on it is silent.
#[test]
fn a_deck_plays_the_demo_and_records() {
    let a = SimAudio::new(&Config { tracks: 32, seed: 1, ..Config::default() });
    let band = a.band;
    let d = deck(a, None);
    d.state(0);
    mode(&d, Mode::Play);
    run(&d, 1);
    let s = d.state(0);
    let want = band.level(2, 0.0);
    assert!((s.tracks[2].peak_db as f64 - want).abs() <= 0.5, "the hats: {} for {want}", s.tracks[2].peak_db);
    assert!(s.tracks[30].peak_db <= -100.0, "nothing is on track 31");

    mode(&d, Mode::Stop);
    d.command(Command::LoadTake { take: 3 }).unwrap();
    d.command(Command::Arm { track: 2, on: true }).unwrap();
    mode(&d, Mode::Rec);
    run(&d, 200);
    mode(&d, Mode::Stop);
    run(&d, 1);
    d.command(Command::Arm { track: 2, on: false }).unwrap();
    d.command(Command::Rtz).unwrap();
    run(&d, 1);
    d.state(0);
    mode(&d, Mode::Play);
    run(&d, 50);
    let s = d.state(0);
    assert!(s.tracks[2].peak_db >= -40.0, "the hats, recorded: {}", s.tracks[2].peak_db);
    assert!(s.tracks[1].peak_db <= -100.0, "the snare wasn't: {}", s.tracks[1].peak_db);
}

/// The same seed is the same trouble, and there's none of a recording's while stopped.
#[test]
fn trouble_repeats() {
    let once = || {
        let log = Arc::new(Log::discard());
        let a = SimAudio::new(&Config { tracks: 8, seed: 7, ..Config::default() })
            .with_trouble(Duration::from_millis(200), log.clone());
        let d = deck(a, Some(log.clone()));
        run(&d, 2000);
        let h = d.state(0).health;
        assert_eq!((h.underruns, h.dropped), (0, 0), "stopped: {h:?}");
        mode(&d, Mode::Play);
        run(&d, 2000);
        let h = d.state(0).health;
        assert!(h.underruns > 0 && h.dropped == 0, "playing: {h:?}");
        (h.underruns, h.xruns, log.warnings_since(0))
    };
    assert_eq!(once(), once());
}
