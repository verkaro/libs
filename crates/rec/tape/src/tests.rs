use super::*;
use file_wav::{Format, Writer};
use rec_deck::{Audio, Config, Deck};
use rec_protocol::{Command, Engine, Health, Refusal, Role};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("rec-tape-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        TempDir(d)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
}

/// A log the test can read.
#[derive(Clone, Default)]
struct Term(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Term {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn take_file(dir: &Path, take: u32, track: usize, frames: usize, rate: u32) {
    let d = dir.join(format!("take{take:02}"));
    fs::create_dir_all(&d).unwrap();
    let name = format!("{track:02}-x.wav");
    let mut w = Writer::create(d.join(&name), rate, Format::F32).unwrap();
    w.write(&vec![0.0; frames]).unwrap();
    w.close().unwrap();
    let mut idx = fs::OpenOptions::new().append(true).create(true).open(d.join("segments.txt")).unwrap();
    writeln!(idx, "{name}  track {track}  at 0").unwrap();
}

/// A take operation where no take has ever been exported.
fn take_op(
    d: &Deck<NopAudio>,
    tp: &Tape,
    dir: &Path,
    busy: Option<Refusal>,
    op: rec_protocol::TakeOp,
) -> Result<rec_protocol::TakeFiles, Refusal> {
    crate::take_op(d, tp, dir, busy, op, &|_| "never".into())
}

struct NopAudio;

impl Audio for NopAudio {
    fn process(&mut self, _: u32, _: i64, _: usize, _: &[Source], _: &mut [f64]) {}
    fn disk_free(&self) -> i64 {
        1_000_000_000_000
    }
    fn bytes_per_track_second(&self) -> i64 {
        1
    }
    fn health(&self) -> Health {
        Health::default()
    }
}

#[test]
fn deck_takes() {
    let dir = TempDir::new("deck_takes");
    fs::write(
        dir.0.join("dexter.yaml"),
        "jack: {driver: dummy, rate: 96000, period: 512}\ntracks: [{name: A, input: 1}]\n",
    )
    .unwrap();
    // take01 at 48 kHz, on tracks 1, 2 and 10; take02 at 96 kHz.
    take_file(&dir.0, 1, 1, 48000, 48000);
    take_file(&dir.0, 1, 2, 48000, 48000);
    take_file(&dir.0, 1, 10, 48000, 48000);
    fs::write(dir.0.join("take01/markers.txt"), "0:00:00.5  frame 24000  mark 1\n").unwrap();
    take_file(&dir.0, 2, 1, 96000, 96000);

    let p = Project::open(&dir.0, &["system:capture_1".to_string()]).unwrap();
    let term = Term::default();
    let log = Arc::new(Log::new(Some(Box::new(term.clone())), None).unwrap());
    let tp = Tape::open(&p, log).unwrap();
    let st = tp.deck_takes();
    let (takes, cur) = (st.takes, st.current);
    let ids: Vec<u32> = takes.iter().map(|t| t.id).collect();
    assert_eq!(
        (ids, cur, st.next_id, st.safe),
        (vec![1, 2], 2, 3, true),
        "takes 1 and 2, on the last, with audio on it, and SAFE on"
    );
    assert_eq!(
        (takes[0].length, takes[0].marks.clone()),
        (96000, vec![48000]),
        "the 48 kHz take in 96 kHz positions"
    );
    assert_eq!(takes[0].refuse, "take 1 is 48 kHz, the project 96 kHz");
    assert_eq!((takes[1].length, takes[1].refuse.as_str()), (96000, ""));
    let on = |n: usize| (0..8).map(|t| t < n).collect::<Vec<_>>();
    let recorded: Vec<Vec<bool>> = takes.iter().map(|t| t.recorded.clone()).collect();
    assert_eq!(recorded, [on(2), on(1)], "track 1 is on tape in both, track 2 in take 1");
    let logged = String::from_utf8(term.0.lock().unwrap().clone()).unwrap();
    assert!(
        logged.contains("take01 has 10 tracks, the track list 8: tracks 9-10 of it aren't played."),
        "{logged}"
    );

    let cfg = Config {
        tracks: 8,
        rate: 96000,
        takes,
        current: cur,
        next_id: st.next_id,
        safe: st.safe,
        ..Config::default()
    };
    let d = Deck::new(cfg, NopAudio);
    let id = d.connect(Role::Deck).unwrap();
    let seen = d.state(id);
    assert!(seen.safe, "the restarted engine starts SAFE");
    assert_eq!(seen.take, 2);
    assert_eq!(
        d.command(Command::Arm { track: 0, on: true }),
        Err(Refusal::Safe),
        "nothing is armed to record over the last take until SAFE is lifted"
    );
    assert_eq!(
        d.command(Command::LoadTake { take: 1 }),
        Err(Refusal::Other("take 1 is 48 kHz, the project 96 kHz".into()))
    );
    assert_eq!(d.command(Command::LoadTake { take: 2 }), Ok(()));
}

#[test]
fn records_plays_and_marks() {
    let dir = TempDir::new("records");
    fs::write(dir.0.join("dexter.yaml"), "jack: {driver: dummy, rate: 48000, period: 512}\ncrossfade_ms: 0\ntracks: [{name: A, input: 1}, {name: B, input: 2}]\n").unwrap();
    let p = Project::open(&dir.0, &["a:1".to_string(), "a:2".to_string()]).unwrap();
    let tp = Tape::open(&p, Arc::new(Log::discard())).unwrap();
    let st = tp.deck_takes();
    assert_eq!((st.current, st.next_id, st.safe), (1, 2, false), "a project with no takes: a new take 1");
    // Two blocks recorded on track 2, then a punch out: the segment ends.
    tp.track(1, 1, 0, Source::Record, &[0.5; 10], None);
    tp.track(1, 1, 10, Source::Record, &[0.25; 10], None);
    tp.sync();
    tp.track(1, 1, 20, Source::Tape, &[], None);
    let mut out = [0.0f32; 20];
    tp.track(1, 1, 0, Source::Tape, &[], Some(&mut out));
    assert_eq!((out[9], out[10]), (0.5, 0.25), "the ended segment plays");
    // Read back afresh from the disk, as TRIM's quiet does: the engine's tracks asked for.
    assert_eq!(tp.read_back(1, &[1, 0], 8, 4), Some(vec![vec![0.5, 0.5, 0.25, 0.25], vec![0.0; 4]]));
    tp.store().mark(1, 15).unwrap();
    assert_eq!(fs::read_to_string(dir.0.join("take01/markers.txt")).unwrap().lines().count(), 1);
    // Moving to another take closes this one.
    tp.track(2, 0, 0, Source::Record, &[0.1; 10], None);
    tp.close().unwrap();
    let takes = p.takes().unwrap();
    assert_eq!((takes.len(), takes[0].length(), takes[1].length()), (2, 20, 10));
    assert_eq!(tp.write_error(), "");
}

#[test]
fn errors_are_shown_once() {
    let dir = TempDir::new("errors");
    fs::write(
        dir.0.join("dexter.yaml"),
        "jack: {driver: dummy, rate: 48000, period: 512}\ntracks: [{name: A, input: 1}]\n",
    )
    .unwrap();
    let p = Project::open(&dir.0, &["a:1".to_string()]).unwrap();
    let log = Arc::new(Log::discard());
    let tp = Tape::open(&p, log.clone()).unwrap();
    for _ in 0..3 {
        tp.write(1, 9, 0, &[0.0; 4]); // no track 10
    }
    assert_eq!(tp.write_error(), "no track 10");
    assert_eq!(log.warnings_since(0), ["no track 10"], "reported once");
}

/// Takes from before reels are put on them in order, once, and written down; a new take's reel is
/// written when the first of it is, not before; the trash keeps its tape until it's emptied.
#[test]
fn takes_are_on_reels() {
    let dir = TempDir::new("reels");
    // A take is a short file placed far along: a reel is 55 minutes.
    let yaml = "jack: {driver: dummy, rate: 48000, period: 512}\ntracks: [{name: A, input: 1}]\n";
    fs::write(dir.0.join("dexter.yaml"), yaml).unwrap();
    let minute = 48_000 * 60;
    let long = |take: u32, minutes: i64| {
        take_file(&dir.0, take, 1, 48000, 48000);
        let at = minutes * minute - 48000;
        let name = format!("take{take:02}/segments.txt");
        fs::write(dir.0.join(name), format!("01-x.wav  track 1  at {at}\n")).unwrap();
    };
    for (take, minutes) in [(1, 30), (2, 20), (3, 10), (4, 60), (5, 1)] {
        long(take, minutes);
    }
    let open = || {
        let p = Project::open(&dir.0, &["system:capture_1".to_string()]).unwrap();
        let tp = Tape::open(&p, Arc::new(Log::discard())).unwrap();
        (p, tp)
    };
    let on = |tp: &Tape| tp.deck_takes().takes.iter().map(|t| t.reel).collect::<Vec<_>>();
    let log = || fs::read_to_string(dir.0.join("takes.txt")).unwrap_or_default();
    {
        let (_p, tp) = open();
        assert_eq!(on(&tp), [1, 1, 2, 3, 4], "10 doesn't fit after 50 of 55; 60 has a reel of its own");
        assert_eq!(tp.deck_takes().reel, 55 * minute);
    }
    let written = log();
    assert_eq!(written.lines().count(), 5);
    let (_p, tp) = open();
    assert_eq!((on(&tp), log()), (vec![1, 1, 2, 3, 4], written.clone()), "the same, written once");

    let st = tp.deck_takes();
    let cfg = Config {
        rate: 48000,
        takes: st.takes,
        current: st.current,
        next_id: st.next_id,
        reel: Some(st.reel),
        trashed: st.trashed,
        store: Some(tp.store()),
        ..Config::default()
    };
    let d = Deck::new(cfg, NopAudio);
    let id = d.connect(Role::Deck).unwrap();
    assert_eq!(d.command(Command::NewReel), Ok(()));
    let r = d.state(id).reel.unwrap();
    assert_eq!((d.state(id).take, r.number, r.left), (6, 5, 55 * minute));
    assert_eq!(log(), written, "nothing is on it yet");
    tp.write(6, 0, 0, &[0.1; 512]);
    tp.write(6, 0, 512, &[0.1; 512]);
    assert_eq!(rec_project::reels(&dir.0).get(&6), Some(&5));
    assert_eq!(log().lines().count(), 6, "one line a take");

    // Into the trash and out for good: its tape is free only then.
    assert_eq!(d.command(Command::LoadTake { take: 2 }), Ok(()));
    let left = || d.state(id).reel.unwrap().left / minute;
    assert_eq!(left(), 5);
    let op = |op| take_op(&d, &tp, &dir.0, None, op).unwrap();
    op(rec_protocol::TakeOp::Trash { takes: vec![1] });
    assert_eq!(left(), 5);
    let trashed = {
        let p = rec_project::read_trashed_take(&dir.0, 1).unwrap();
        p.length()
    };
    assert_eq!(trashed, 30 * minute);
    op(rec_protocol::TakeOp::EmptyTrash);
    assert_eq!(left(), 35);
}

/// A project at 48 kHz with one track in take 1: 10 s of quiet, with full scale for 100 frames
/// at 5 s.
fn a_burst(name: &str) -> (TempDir, Project) {
    let dir = TempDir::new(name);
    fs::write(
        dir.0.join("dexter.yaml"),
        "jack: {driver: dummy, rate: 48000, period: 512}\ntracks: [{name: A, input: 1}, {name: B, input: 2}]\n",
    )
    .unwrap();
    let d = dir.0.join("take01");
    fs::create_dir_all(&d).unwrap();
    let mut audio = vec![0.01f32; 480_000];
    audio[240_000..240_100].fill(-1.0);
    let mut w = Writer::create(d.join("02-B.wav"), 48000, Format::F32).unwrap();
    w.write(&audio).unwrap();
    w.close().unwrap();
    fs::write(d.join("segments.txt"), "02-B.wav  track 2  at 0\n").unwrap();
    let p = Project::open(&dir.0, &["system:capture_1".into(), "system:capture_2".into()]).unwrap();
    (dir, p)
}

/// The tape going by: every sample of a second or less, whichever way; slices of more; and
/// silence past the end, and in a take with nothing on it.
#[test]
fn passing_levels() {
    let (_dir, p) = a_burst("passing");
    let log = Arc::new(Log::discard());
    let tp = Tape::open(&p, log.clone()).unwrap();
    let mut r = Passing::new(&tp, log);
    let mut read = |take, from, to| {
        let mut peaks = [0.0; 2];
        r.read(take, from, to, &mut peaks);
        peaks
    };
    assert_eq!(read(1, 230_000, 240_001), [0.0, 1.0], "its first frame, and the last read");
    assert_eq!(read(1, 230_000, 240_000), [0.0, 0.01], "not yet");
    assert_eq!(read(1, 260_000, 240_099), [0.0, 1.0], "backwards");
    assert_eq!(read(1, 200_000, 248_000), [0.0, 1.0], "a whole second");
    assert_eq!(read(1, 0, 480_000)[1], 0.01, "a long stretch: slices, which can miss a peak");
    assert_eq!(read(1, 480_000, 2_000_000), [0.0, 0.0], "past the end");
    assert_eq!(read(1, 1000, 1000), [0.0, 0.0], "nowhere");
    assert_eq!(read(7, 0, 48_000), [0.0, 0.0], "a take with nothing on it");
}

/// On its own thread: the levels come soon after, once each, and none from a wind that's over.
#[test]
fn passing_thread() {
    let (dir, p) = a_burst("passing_thread");
    let term = Term::default();
    let log = Arc::new(Log::new(Some(Box::new(term.clone())), None).unwrap());
    let tp = Tape::open(&p, log.clone()).unwrap();
    let mut t = PassingThread::start(&tp, log);
    let mut peaks = [0.0; 2];
    let until = Instant::now() + Duration::from_secs(10);
    for k in 0..5 {
        t.wound(1, 210_000 + k * 8000, 218_000 + k * 8000); // under a second, read as one or not
    }
    let mut most = SILENCE;
    while most < 0.0 && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
        t.take_peaks(&mut peaks);
        assert_eq!(peaks[0], SILENCE);
        most = most.max(peaks[1]);
    }
    assert_eq!(most, 0.0, "full scale went by");
    t.rest();
    t.take_peaks(&mut peaks);
    assert_eq!(peaks, [SILENCE; 2], "the wind's over");
    // Files that have gone: said once, and the thread goes on.
    fs::remove_file(dir.0.join("take01/02-B.wav")).unwrap();
    fs::create_dir(dir.0.join("take01/02-B.wav")).unwrap();
    for _ in 0..5 {
        t.wound(1, 200_000, 248_000);
        std::thread::sleep(Duration::from_millis(20));
    }
    t.take_peaks(&mut peaks);
    assert_eq!(peaks, [SILENCE; 2]);
    drop(t);
    let said = String::from_utf8(term.0.lock().unwrap().clone()).unwrap();
    assert!(said.matches("can't show take01's levels").count() <= 1, "{said}");
}

const SILENCE: f64 = -120.0;

/// What's kept with a project comes back when it's next open, for a recorder by any name: the mixes'
/// ports are its client's, and a name, a mute, a polarity and a level are as they were left.
#[test]
fn the_desk_is_as_it_was_left() {
    let dir = TempDir::new("desk");
    let yaml = "jack: {driver: dummy, rate: 48000, period: 64}\ntracks: [{name: A, input: 1}, {name: B, input: 2}]\n";
    fs::write(dir.0.join("dexter.yaml"), yaml).unwrap();
    let caps = ["system:capture_1".to_string(), "system:capture_2".to_string()];
    let numbers: Vec<usize> = (1..=8).collect();
    let open = || {
        let p = Project::open(&dir.0, &caps).unwrap();
        let desk = Desk::new(&p, caps.to_vec(), Vec::new(), Arc::new(Log::discard()));
        let d = Deck::new(Config { tracks: p.tracks().len(), ..Config::default() }, NopAudio);
        desk.restore(&d, "capstan", &numbers);
        (p, desk, d)
    };
    {
        let (_p, desk, d) = open();
        assert_eq!(d.mixes().unwrap()[0].ports, ["capstan:monitor_L", "capstan:monitor_R"]);
        for c in [
            Command::TrackName { track: 1, name: "Cello".into() },
            Command::Mute { track: 1, on: true },
            Command::Phase { track: 0, on: true },
            Command::MixSet { mix: 0, track: 0, db: Some(-6.0), pan: Some(0.5) },
        ] {
            desk.command(&d, &numbers, c).unwrap();
        }
        desk.flush_mixes();
    }
    let (_p, desk, d) = open();
    assert_eq!(desk.names(&[1, 2]).unwrap(), ["A", "Cello"]);
    assert_eq!(desk.saved_mutes(&numbers), [1]);
    assert_eq!(d.mutes().0[..2], [false, true]);
    let strip = d.mixes().unwrap()[0].tracks[0];
    assert_eq!((strip.db, strip.pan), (-6.0, 0.5));
    assert_eq!(rec_project::read_phase(&dir.0).into_iter().collect::<Vec<_>>(), [1]);
    assert_eq!(fs::read_to_string(dir.0.join("dexter.yaml")).unwrap(), yaml, "none of it is in the settings");
    // The track list and the settings, changed only while stopped.
    let (info, list) = (desk.info().unwrap(), desk.tracks().unwrap());
    assert_eq!((info.jack.period, list.tracks.len(), list.pending), (64, 8, false));
    let mut edits: Vec<_> = list.tracks.into_iter().map(|t| t.edit).collect();
    edits[0].offset = 5;
    assert!(matches!(desk.set_tracks(&edits, rec_protocol::Mode::Play), Err(Refusal::Rolling)));
    assert_eq!(desk.set_tracks(&edits, rec_protocol::Mode::Stop).unwrap().offsets, [(1, 5)]);
}

/// Two tracks through different converters, written block by block: the place of the one measured moves in the
/// pass, and its files are the punch's still. What's read back from the disk, and what REVERT takes, go by both.
#[test]
fn a_place_for_each_track_and_block() {
    let dir = TempDir::new("placed");
    let yaml = "jack: {driver: dummy, rate: 48000, period: 64}\ntracks: [{name: A, input: 1}, {name: B, input: 9}]\n";
    fs::write(dir.0.join("dexter.yaml"), yaml).unwrap();
    let inputs: Vec<String> = (1..=16).map(|n| format!("system:capture_{n}")).collect();
    let p = Project::open(&dir.0, &inputs).unwrap();
    let tp = Tape::open(&p, Arc::new(Log::discard())).unwrap();
    tp.set_placed("jack 512");
    let mut store = tp.store();
    store.pass(1);
    for track in 0..2 {
        tp.begin(1, track, 3200);
    }
    for k in 0..200 {
        let (pos, word) = if k < 100 { (k * 64, "marker 694") } else { (k * 64 + 6, "marker 700 moved +6") };
        tp.write_placed(1, 0, pos, &[0.5; 64], word);
        tp.write_placed(1, 1, k * 64, &[0.5; 64], "recalled 700");
    }
    for track in 0..2 {
        tp.punch_out(1, track, 9600);
        tp.end(1, track);
    }
    tp.write(1, 1, 20_000, &[0.5; 64]);
    tp.close().unwrap();
    let index = fs::read_to_string(dir.0.join("take01/segments.txt")).unwrap();
    let words: Vec<&str> = index.lines().filter_map(|l| l.split_once("  placed ").map(|(_, w)| w)).collect();
    assert_eq!(words, ["marker 694", "recalled 700", "marker 700 moved +6", "jack 512"], "{index}");
    let heard = tp.read_back(1, &[0, 1], 3400, 6000).unwrap();
    assert!(heard[1].iter().all(|&v| v == 0.5), "a track whose place held");
    let gap: Vec<usize> = (0..6000).filter(|&i| heard[0][i] != 0.5).collect();
    assert_eq!(gap, (3000..3006).collect::<Vec<_>>(), "6 frames of silence at 6400, and no fade");
    assert_eq!(store.revert(1).unwrap().files.len(), 4, "the pass's files, both of track 1's with them");
    assert_eq!(tp.write_error(), "");
}
