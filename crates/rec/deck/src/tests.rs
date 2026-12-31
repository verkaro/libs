use super::*;
use std::collections::HashMap;
use std::io::{self, Write};

/// A second of positions: the tests' decks run at 100 frames a second.
const SEC: i64 = 100;

/// A minimal backend: every input sits at a fixed level, and takes remember what was recorded
/// at each position.
struct TestAudio {
    input: Vec<f64>,
    /// Take → position → level per track.
    tapes: HashMap<u32, HashMap<i64, Vec<f64>>>,
    free: i64,
    /// What record_span was told.
    spans: Vec<(i64, i64)>,
    /// The latest block's sources.
    last: Vec<Source>,
    /// What read_back plays: loud, but for these quiet stretches; none, it can't read. And the
    /// tracks it was asked for.
    gaps: Vec<(i64, i64)>,
    asked: Vec<Vec<usize>>,
    /// Every set_live, in order.
    live: Vec<Vec<bool>>,
    /// How fast the tape wound, block by block.
    speeds: Vec<f64>,
    /// Every wound, in order.
    wound: Vec<(u32, i64, i64)>,
}

impl TestAudio {
    fn new(tracks: usize) -> TestAudio {
        TestAudio {
            input: (0..tracks).map(|i| -10.0 - i as f64).collect(),
            tapes: HashMap::new(),
            free: 1_000_000_000_000,
            spans: Vec::new(),
            last: Vec::new(),
            gaps: Vec::new(),
            asked: Vec::new(),
            live: Vec::new(),
            speeds: Vec::new(),
            wound: Vec::new(),
        }
    }
}

impl Audio for TestAudio {
    fn process(&mut self, take: u32, pos: i64, _frames: usize, src: &[Source], peaks: &mut [f64]) {
        self.last = src.to_vec();
        let n = src.len();
        let tape = self.tapes.entry(take).or_default();
        for (i, s) in src.iter().enumerate() {
            peaks[i] = SILENCE_DB;
            match s {
                Source::Record => {
                    tape.entry(pos).or_insert_with(|| vec![SILENCE_DB; n])[i] = self.input[i];
                    peaks[i] = self.input[i];
                    self.free -= 1000;
                }
                Source::Tape => {
                    if let Some(at) = tape.get(&pos) {
                        peaks[i] = at[i];
                    }
                }
                Source::Input => peaks[i] = self.input[i],
                Source::Silent | Source::Wind => {}
            }
        }
    }

    fn disk_free(&self) -> i64 {
        self.free
    }

    fn health(&self) -> Health {
        Health { xruns: 3, ..Health::default() }
    }

    fn bytes_per_track_second(&self) -> i64 {
        1000
    }

    fn record_span(&mut self, from: i64, until: i64) {
        self.spans.push((from, until));
    }

    fn wound(&mut self, take: u32, from: i64, to: i64) {
        self.wound.push((take, from, to));
    }

    fn winding(&mut self, speed: f64) {
        self.speeds.push(speed);
    }

    fn set_live(&mut self, live: &[bool]) {
        self.live.push(live.to_vec());
    }

    fn read_back(&mut self, _take: u32, tracks: &[usize], pos: i64, frames: usize) -> Option<Vec<Vec<f32>>> {
        if self.gaps.is_empty() {
            return None;
        }
        self.asked.push(tracks.to_vec());
        let at = |p: i64| if self.gaps.iter().any(|&(a, b)| p >= a && p < b) { 0.001 } else { 0.5 };
        Some(tracks.iter().map(|_| (0..frames as i64).map(|k| at(pos + k)).collect()).collect())
    }
}

/// A deck, with the deck server connected as client 0.
fn deck_with(cfg: Config) -> Deck<TestAudio> {
    let tracks = cfg.tracks;
    let d = Deck::new(cfg, TestAudio::new(tracks));
    assert_eq!(d.connect(Role::Deck), Ok(0));
    d
}

/// The deck as client 0 sees it.
trait Seen {
    fn seen(&self) -> State;
}

impl Seen for Deck<TestAudio> {
    fn seen(&self) -> State {
        self.state(0)
    }
}

/// Eight tracks, on a take with length frames recorded.
fn recorded(length: i64) -> Deck<TestAudio> {
    let takes = vec![Take { length, ..Take::default() }];
    deck_with(Config { tracks: 8, rate: 100, takes, ..Config::default() })
}

/// Eight tracks at 100 positions a second.
fn new_test() -> Deck<TestAudio> {
    deck_with(Config { tracks: 8, rate: 100, ..Config::default() })
}

/// Runs n blocks of one frame each.
fn advance(d: &Deck<TestAudio>, n: usize) {
    for _ in 0..n {
        d.advance(1);
    }
}

fn must(d: &Deck<TestAudio>, c: Command) {
    if let Err(e) = d.command(c.clone()) {
        panic!("{c:?}: {e}");
    }
}

fn arm(track: u32, on: bool) -> Command {
    Command::Arm { track, on }
}

fn transport(m: Mode) -> Command {
    Command::Transport { mode: m }
}

fn input(d: &Deck<TestAudio>, track: usize) -> f32 {
    d.with_audio(|a| a.input[track] as f32)
}

/// A log the test can read.
#[derive(Clone, Default)]
struct Term(Arc<Mutex<Vec<u8>>>);

impl Write for Term {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Term {
    fn log(&self) -> Arc<Log> {
        Arc::new(Log::new(Some(Box::new(self.clone())), None).unwrap())
    }

    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

#[test]
fn sources() {
    let d = new_test();
    must(&d, arm(0, true));
    advance(&d, 1);
    let s = d.seen();
    assert_eq!(s.tracks[0].peak_db, input(&d, 0), "stopped: an armed track shows its input");
    assert_eq!(s.tracks[1].peak_db, SILENCE_DB as f32, "stopped: an unarmed track is silent");
    // Recorded on track 2, then PLAY: unarmed it plays its tape; armed (a punch rehearsal) it's
    // on its input instead.
    must(&d, arm(0, false));
    must(&d, arm(1, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 10);
    must(&d, transport(Mode::Stop));
    d.with_audio(|a| a.input[1] = -30.0); // the performer, rehearsing, is quieter than the take
    must(&d, Command::Rtz);
    must(&d, arm(1, false));
    must(&d, Command::AutoInput { on: false });
    must(&d, transport(Mode::Play));
    advance(&d, 1);
    assert_eq!(d.seen().tracks[1].peak_db, -11.0, "PLAY, unarmed: the track plays its tape");
    must(&d, arm(1, true));
    advance(&d, 1);
    let s = d.seen();
    assert_eq!(
        (s.tracks[1].peak_db, s.tracks[1].recording),
        (-30.0, false),
        "PLAY, armed: its input, not recording"
    );
}

#[test]
fn record_then_play_back() {
    let d = new_test();
    must(&d, arm(2, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 200); // 2 s
    must(&d, transport(Mode::Stop));
    must(&d, Command::Rtz);
    must(&d, arm(2, false));
    d.seen(); // reset the peaks
    assert_eq!(d.takes()[0].length, 2 * SEC);
    must(&d, transport(Mode::Play));
    advance(&d, 50);
    let s = d.seen();
    assert_eq!(s.tracks[2].peak_db, input(&d, 2), "the recorded track plays back");
    assert_eq!(s.tracks[1].peak_db, SILENCE_DB as f32, "an unrecorded track plays silence");
    assert_eq!(s.position, 50);
}

#[test]
fn punch_in_and_out() {
    let d = new_test();
    must(&d, transport(Mode::Play));
    advance(&d, 10);
    must(&d, arm(2, true));
    assert!(!d.seen().tracks[2].recording, "armed during PLAY doesn't record");
    must(&d, transport(Mode::Rec)); // punch in
    let s = d.seen();
    assert!(s.mode == Mode::Rec && s.tracks[2].recording, "REC during PLAY punches in");
    must(&d, arm(3, true));
    assert!(d.seen().tracks[3].recording, "arming during REC punches the track in");
    must(&d, transport(Mode::Rec)); // punch out
    assert_eq!(d.seen().mode, Mode::Play, "REC during REC punches out to PLAY");
    must(&d, transport(Mode::Rec));
    must(&d, transport(Mode::Play));
    assert_eq!(d.seen().mode, Mode::Play, "PLAY during REC punches out to PLAY");
    must(&d, transport(Mode::Play));
    assert_eq!(d.seen().mode, Mode::Stop, "PLAY during PLAY stops");
}

#[test]
fn safe() {
    let d = new_test();
    must(&d, Command::Safe { on: true });
    assert_eq!(d.command(arm(0, true)), Err(Refusal::Safe));
    assert_eq!(d.command(transport(Mode::Rec)), Err(Refusal::Safe));
    must(&d, Command::Safe { on: false });
    must(&d, transport(Mode::Rec));
    assert_eq!(d.command(Command::Safe { on: true }), Err(Refusal::SafeInRec));
    must(&d, Command::Safe { on: false });
}

#[test]
fn marks_and_locate() {
    let d = recorded(6 * SEC); // the last mark is at the end
    must(&d, transport(Mode::Play));
    for n in [100, 300, 200] {
        // marks at 1 s, 4 s, 6 s
        advance(&d, n);
        must(&d, Command::Mark);
    }
    must(&d, Command::Mark); // a duplicate at the same spot is ignored
    must(&d, transport(Mode::Stop));
    assert_eq!(d.seen().marks, [SEC, 4 * SEC, 6 * SEC]);
    must(&d, Command::Locate { dir: -1 }); // sitting on 6 s: previous is 4 s
    assert_eq!(d.seen().position, 4 * SEC);
    must(&d, Command::Locate { dir: 1 });
    assert_eq!(d.seen().position, 6 * SEC);
    assert_eq!(d.command(Command::Locate { dir: 1 }), Err(Refusal::NoMark));
    must(&d, transport(Mode::Rec));
    assert_eq!(d.command(Command::Locate { dir: -1 }), Err(Refusal::Recording));
}

#[test]
fn takes() {
    let d = new_test();
    must(&d, transport(Mode::Play));
    assert_eq!(d.command(Command::NewTake), Err(Refusal::Rolling));
    must(&d, transport(Mode::Stop));
    must(&d, Command::NewTake);
    let s = d.seen();
    assert_eq!((s.take, s.take_count, s.position), (2, 2, 0));
    must(&d, Command::LoadTake { take: 1 });
    assert_eq!(d.seen().take, 1);
    assert_eq!(d.command(Command::LoadTake { take: 9 }), Err(Refusal::NoTake));
}

#[test]
fn shuttle() {
    let d = new_test();
    assert_eq!(d.command(transport(Mode::Ff)), Err(Refusal::EmptyTake));
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 1000); // 10 s recorded
    assert_eq!(d.command(transport(Mode::Rew)), Err(Refusal::Recording));
    must(&d, transport(Mode::Stop));
    must(&d, transport(Mode::Rew));
    advance(&d, 600); // 10 s back: 2 s at 1×, then the ramp; about 4.7 s
    let s = d.seen();
    assert_eq!((s.mode, s.position), (Mode::Stop, 0));
    must(&d, transport(Mode::Ff));
    advance(&d, 600); // FF stops at the end of what's recorded
    let s = d.seen();
    assert_eq!((s.mode, s.position), (Mode::Stop, 10 * SEC));
}

#[test]
fn clip_latch() {
    let d = new_test();
    d.with_audio(|a| a.input[5] = 0.5);
    must(&d, arm(5, true));
    advance(&d, 1);
    must(&d, arm(5, false));
    must(&d, Command::ClearClip { track: 4 });
    assert!(d.seen().tracks[5].clipped, "a peak at 0 dBFS latches; clearing track 5 doesn't clear 6");
    must(&d, Command::ClearClip { track: 5 });
    assert!(!d.seen().tracks[5].clipped);
    d.with_audio(|a| (a.input[1], a.input[7]) = (0.0, 1.0));
    must(&d, arm(1, true));
    must(&d, arm(7, true));
    advance(&d, 1);
    must(&d, Command::ClearClips);
    assert!(d.seen().tracks.iter().all(|t| !t.clipped));
    assert_eq!(d.command(Command::ClearClip { track: 8 }), Err(Refusal::NoTrack));
}

#[test]
fn disk_full() {
    let term = Term::default();
    let d = deck_with(Config { tracks: 8, rate: 100, log: Some(term.log()), ..Config::default() });
    d.with_audio(|a| a.free = 5000); // 5 blocks of one track
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 10);
    let s = d.seen();
    assert_eq!((s.mode, s.disk_left_s), (Mode::Play, 0), "a full disk punches out to PLAY");
    assert_eq!(
        d.log_since(0).0.last().map(|l| (l.warn, l.text.as_str())),
        Some((true, "disk full: punched out at 0:00:00.0"))
    );
    assert_eq!(d.takes()[0].length, 5, "the 5 blocks that fitted");
    assert_eq!(d.command(transport(Mode::Rec)), Err(Refusal::DiskFull));
    let log = term.text();
    assert!(log.contains("take01: recording tracks 1 from 0:00:00.0"), "{log}");
    assert!(log.contains("disk full: punched out at 0:00:00.0"), "{log}");
}

#[test]
fn health_and_log() {
    let log = Arc::new(Log::discard());
    let d = deck_with(Config { tracks: 1, rate: 100, log: Some(log.clone()), ..Config::default() });
    log.print("only in the log");
    log.warn("for the screens");
    assert_eq!(d.seen().health.xruns, 3);
    let (lines, last) = d.log_since(0);
    let got: Vec<(bool, &str)> = lines.iter().map(|l| (l.warn, l.text.as_str())).collect();
    assert_eq!(got, [(false, "only in the log"), (true, "for the screens")]);
    assert!(d.log_since(last).0.is_empty(), "each client reads on from where it got to");
}

#[test]
fn existing_takes() {
    let d = deck_with(Config {
        tracks: 2,
        rate: 100,
        takes: vec![Take { length: 300, marks: vec![100], ..Take::default() }, Take::default()],
        ..Config::default()
    });
    let t = d.takes();
    assert_eq!(t.len(), 2);
    assert_eq!((t[0].id, t[0].length, t[0].marks), (1, 3 * SEC, 1));
    assert_eq!(t[1].id, 2);
    let s = d.seen();
    assert_eq!((s.take, s.take_count), (1, 2), "starts at take 1 of 2");
}

struct FailStore(Arc<Mutex<Vec<(u32, i64)>>>);

impl Store for FailStore {
    fn mark(&mut self, take: u32, pos: i64) -> Result<(), String> {
        if pos >= 50 {
            return Err("disk on fire".into());
        }
        self.0.lock().unwrap().push((take, pos));
        Ok(())
    }

    fn unmark(&mut self, take: u32, pos: i64) -> Result<(), String> {
        if pos >= 50 {
            return Err("disk on fire".into());
        }
        self.0.lock().unwrap().retain(|&m| m != (take, pos));
        Ok(())
    }
}

#[test]
fn take_numbers_and_store() {
    let stored = Arc::new(Mutex::new(Vec::new()));
    let d = deck_with(Config {
        tracks: 2,
        rate: 100,
        store: Some(Box::new(FailStore(stored.clone()))),
        current: 7,
        takes: vec![Take { id: 2, length: 100, ..Take::default() }, Take { id: 7, ..Take::default() }],
        ..Config::default()
    });
    let s = d.seen();
    assert_eq!((s.take, s.take_count), (7, 2), "starts on take 7");
    must(&d, Command::Mark);
    assert_eq!(*stored.lock().unwrap(), [(7, 0)]);
    must(&d, Command::NewTake);
    assert_eq!(d.seen().take, 8, "NewTake after take 7");
    must(&d, Command::LoadTake { take: 2 });
    assert_eq!(d.command(Command::LoadTake { take: 3 }), Err(Refusal::NoTake));
    must(&d, transport(Mode::Play));
    advance(&d, 60);
    assert_eq!(
        d.command(Command::Mark),
        Err(Refusal::Other("disk on fire".into())),
        "a store failure refuses the mark"
    );
    assert!(d.seen().marks.is_empty(), "a mark that couldn't be saved isn't kept");
}

#[test]
fn next_goes_to_the_end() {
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        takes: vec![Take { length: 500, marks: vec![100], ..Take::default() }],
        ..Config::default()
    });
    must(&d, Command::Locate { dir: 1 });
    assert_eq!(d.seen().position, 100);
    must(&d, Command::Locate { dir: 1 });
    assert_eq!(d.seen().position, 500, "no mark ahead: the end of the recording");
    assert_eq!(d.command(Command::Locate { dir: 1 }), Err(Refusal::NoMark), "already at the end");
    must(&d, Command::Locate { dir: -1 });
    must(&d, Command::Locate { dir: -1 });
    assert_eq!(d.seen().position, 0, "no mark behind: zero");

    // During PLAY, a jump to a mark keeps playing; to the end, it stops.
    must(&d, transport(Mode::Play));
    must(&d, Command::Locate { dir: 1 });
    assert_eq!((d.seen().position, d.seen().mode), (100, Mode::Play));
    must(&d, Command::Locate { dir: -1 });
    assert_eq!((d.seen().position, d.seen().mode), (0, Mode::Play));
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Locate { dir: 1 });
    assert_eq!((d.seen().position, d.seen().mode), (500, Mode::Stop));
}

/// A mark sits on audio: past the end of the recording it's refused, but not while recording,
/// which extends the take.
#[test]
fn no_marks_past_the_end() {
    let d = recorded(SEC);
    must(&d, transport(Mode::Play));
    advance(&d, 100);
    must(&d, Command::Mark); // at the end
    advance(&d, 1);
    assert_eq!(d.command(Command::Mark), Err(Refusal::PastEnd));
    must(&d, transport(Mode::Stop));
    assert_eq!(d.command(Command::Mark), Err(Refusal::PastEnd), "stopped past the end");
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 50);
    must(&d, Command::Mark);
    assert_eq!(d.seen().marks, [SEC, SEC + 51]);
}

/// The vi keys' command: move, then play or stop, as one.
#[test]
fn go() {
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        takes: vec![Take { length: 1000, marks: vec![300, 600], ..Take::default() }],
        ..Config::default()
    });
    let go = |to, then| Command::Go { to, then, mark: None };
    let seen = |d: &Deck<TestAudio>| (d.seen().position, d.seen().mode);
    must(&d, go(Target::Next, Then::Play));
    assert_eq!(seen(&d), (300, Mode::Play), "from STOP: jumps and plays");
    must(&d, go(Target::Next, Then::Play));
    must(&d, go(Target::Prev, Then::Play));
    assert_eq!(seen(&d), (300, Mode::Play), "within 1 s of 600: one further");
    must(&d, go(Target::Next, Then::Stop));
    assert_eq!(seen(&d), (600, Mode::Stop), "jump and stop, from PLAY");
    must(&d, transport(Mode::Ff));
    must(&d, go(Target::Zero, Then::Play));
    assert_eq!(seen(&d), (0, Mode::Play), "from FF too");
    must(&d, transport(Mode::Rew));
    must(&d, go(Target::Here, Then::Play));
    assert_eq!(seen(&d).1, Mode::Play, "here: play where the wind ended");
    must(&d, go(Target::Here, Then::Stop));
    assert_eq!(seen(&d).1, Mode::Stop);
    must(&d, go(Target::End, Then::Play));
    assert_eq!(seen(&d), (1000, Mode::Stop), "the end always stops");
    must(&d, go(Target::Prev, Then::Play));
    must(&d, go(Target::Next, Then::Play));
    assert_eq!(seen(&d), (1000, Mode::Stop), "no mark ahead: the end, stopped");
    assert_eq!(d.command(go(Target::Next, Then::Play)), Err(Refusal::NoMark), "at the end");
    // A mark by its number, from the end: the 2nd, rolling.
    let mark = |n, then| Command::Go { to: Target::Mark, then, mark: Some(n) };
    must(&d, mark(2, Then::Play));
    assert_eq!(seen(&d), (600, Mode::Play), "mark 2, rolling");
    must(&d, mark(1, Then::Stop));
    assert_eq!(seen(&d), (300, Mode::Stop), "mark 1, stopped");
    assert_eq!(d.command(mark(3, Then::Play)), Err(Refusal::NotOnMark), "no mark 3");
    assert_eq!(d.command(mark(0, Then::Play)), Err(Refusal::NotOnMark), "marks count from 1");
    assert!(
        matches!(d.command(go(Target::Mark, Then::Play)), Err(Refusal::Other(_))),
        "to mark needs its number"
    );
    assert_eq!(seen(&d), (300, Mode::Stop), "a refused go doesn't move");

    // During REC it's refused whole: nothing moves, and REC goes on.
    must(&d, Command::Rtz);
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 50);
    for to in [Target::Prev, Target::Next, Target::Zero, Target::End, Target::Here] {
        for then in [Then::Play, Then::Stop] {
            assert_eq!(d.command(go(to, then)), Err(Refusal::Recording), "{to:?} {then:?}");
            assert_eq!(seen(&d), (50, Mode::Rec), "{to:?} {then:?}");
        }
    }
}

/// Auto punch-in: PRE freezes the points; PUNCH pre-rolls; the pass punches in and out at
/// their frames, inside blocks, and rolls on.
#[test]
fn auto_punch() {
    let takes = vec![Take { length: 2000, marks: vec![300, 555, 800], ..Take::default() }];
    let d = deck_with(Config { tracks: 2, rate: 100, takes, ..Config::default() });
    let punch = |d: &Deck<TestAudio>| d.seen().punch;
    let blocks = |d: &Deck<TestAudio>, n: usize| (0..n).for_each(|_| d.advance(7));
    let spans = |d: &Deck<TestAudio>| d.with_audio(|a| std::mem::take(&mut a.spans));
    assert_eq!(d.command(Command::Punch), Err(Refusal::NoPre));

    // On a mark, the points follow the counter: that mark and the next. PRE freezes them.
    must(&d, Command::Locate { dir: 1 });
    let p = punch(&d);
    assert_eq!((p.in_point, p.out_point, p.frozen, p.ready), (300, Some(555), false, false));
    must(&d, Command::PunchPre);
    must(&d, Command::Locate { dir: 1 });
    let p = punch(&d);
    assert_eq!((p.pre, p.in_point, p.out_point, p.frozen), (Pre::S5, 300, Some(555), true), "frozen");
    // Set from off, it rehearses until REH is turned off.
    assert!(p.rehearse, "PRE set: rehearsing");
    must(&d, Command::Rehearse { on: false });
    assert_eq!(d.command(Command::Punch), Err(Refusal::NoneArmed));
    must(&d, arm(0, true));
    must(&d, Command::Safe { on: true });
    assert_eq!(d.command(Command::Punch), Err(Refusal::Safe));
    must(&d, Command::Safe { on: false });
    assert!(punch(&d).ready);

    // PUNCH: 5 s before 300 is below zero, so from zero. In at 300, out at 555, inside blocks.
    // Auto input: the armed track plays from tape outside the window, and records inside it.
    let armed_src = |d: &Deck<TestAudio>| d.with_audio(|a| a.last[0]);
    must(&d, Command::Punch);
    assert_eq!((d.seen().position, d.seen().mode, punch(&d).pass), (0, Mode::Play, Pass::PreRoll));
    blocks(&d, 1);
    assert_eq!(armed_src(&d), Source::Tape, "pre-roll: from tape");
    blocks(&d, 42); // to 301: the block 294..301 holds the in-point
    assert_eq!((d.seen().mode, punch(&d).pass), (Mode::Rec, Pass::In));
    assert_eq!(armed_src(&d), Source::Record);
    assert!(d.seen().tracks[0].recording);
    assert_eq!(d.command(Command::PunchPre), Err(Refusal::Recording));
    blocks(&d, 37); // to 560: the block 553..560 holds the out-point
    assert_eq!((d.seen().mode, punch(&d).pass), (Mode::Play, Pass::None), "rolling on");
    blocks(&d, 1);
    assert_eq!(armed_src(&d), Source::Tape, "after the out-point: from tape again");
    must(&d, transport(Mode::Stop));
    blocks(&d, 1);
    assert_eq!(armed_src(&d), Source::Input, "stopped: the pass is over, on its input");
    assert_eq!(spans(&d), [(300, 301), (553, 555)], "at the frames");
    let recorded = d.with_audio(|a| a.tapes[&1].len());
    assert_eq!(recorded, 38, "the blocks from 294 to 553");

    // PRE stays set: PUNCH again is another pass. STOP in the pre-roll ends it.
    must(&d, Command::Punch);
    blocks(&d, 5);
    must(&d, transport(Mode::Stop));
    assert_eq!(punch(&d).pass, Pass::None);

    // Rehearse: the same pass, in PLAY throughout, nothing recorded.
    must(&d, Command::Rehearse { on: true });
    must(&d, Command::Punch);
    blocks(&d, 44);
    assert_eq!((punch(&d).pass, armed_src(&d)), (Pass::In, Source::Input), "rehearsing: quiet inside");
    blocks(&d, 46);
    assert_eq!(armed_src(&d), Source::Tape, "and from tape after");
    assert_eq!((d.seen().mode, spans(&d).len()), (Mode::Play, 0));
    assert_eq!(d.with_audio(|a| a.tapes[&1].len()), 38, "nothing more recorded");
    must(&d, Command::Rehearse { on: false });

    // ROLL: from where the performer parked, which must be before the in-point.
    must(&d, transport(Mode::Stop));
    must(&d, Command::PunchPre);
    must(&d, Command::PunchPre);
    assert_eq!(punch(&d).pre, Pre::Roll);
    assert_eq!(d.command(Command::Punch), Err(Refusal::PastIn), "parked past 300");
    assert!(!punch(&d).ready);
    must(&d, Command::Rtz);
    must(&d, Command::Punch);
    assert_eq!((d.seen().position, punch(&d).pass), (0, Pass::PreRoll), "from where it's parked");
    must(&d, transport(Mode::Stop));

    // PRE off releases the points. On the last mark, the out-point is the end: it records until
    // STOP.
    must(&d, Command::PunchPre);
    assert_eq!((punch(&d).pre, punch(&d).frozen), (Pre::Off, false));
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Locate { dir: 1 }); // 800
    must(&d, Command::PunchPre);
    assert_eq!((punch(&d).in_point, punch(&d).out_point), (800, None));
    must(&d, Command::Rehearse { on: false });
    must(&d, Command::Punch);
    blocks(&d, 400);
    assert_eq!(d.seen().mode, Mode::Rec, "past the end, still recording");
    assert!(d.takes()[0].length > 2000);
    must(&d, transport(Mode::Stop));
    assert_eq!(punch(&d).pass, Pass::None);
}

#[test]
fn unmark() {
    let stored = Arc::new(Mutex::new(Vec::new()));
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        store: Some(Box::new(FailStore(stored.clone()))),
        takes: vec![Take { length: 100, marks: vec![10, 30, 60], ..Take::default() }],
        ..Config::default()
    });
    assert_eq!(d.command(Command::Unmark), Err(Refusal::NotOnMark), "at 0, 0.1 s from the mark at 10");
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Mark);
    assert_eq!(*stored.lock().unwrap(), [], "on the mark at 30: MARK adds nothing");
    must(&d, transport(Mode::Play));
    assert_eq!(d.command(Command::Unmark), Err(Refusal::Rolling));
    must(&d, transport(Mode::Stop));
    assert_eq!(d.seen().position, 30);
    must(&d, Command::Unmark);
    assert_eq!(d.seen().marks, [10, 60]);
    must(&d, Command::Mark);
    assert_eq!(
        (d.seen().marks, stored.lock().unwrap().clone()),
        (vec![10, 30, 60], vec![(1, 30)]),
        "put back"
    );
    must(&d, Command::Unmark);
    assert_eq!(*stored.lock().unwrap(), [], "removed from the store too");
    must(&d, Command::Locate { dir: 1 });
    assert_eq!(
        d.command(Command::Unmark),
        Err(Refusal::Other("disk on fire".into())),
        "a store failure refuses the unmark"
    );
    assert_eq!(d.seen().marks, [10, 60], "and the mark is kept");
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    assert_eq!(d.command(Command::Unmark), Err(Refusal::Recording));
}

#[test]
fn refused_take() {
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        takes: vec![Take::default(), Take { refuse: "take02 is 44100 Hz".into(), ..Take::default() }],
        ..Config::default()
    });
    assert_eq!(d.command(Command::LoadTake { take: 2 }), Err(Refusal::Other("take02 is 44100 Hz".into())));
    assert_eq!(d.seen().take, 1);
}

#[test]
fn blocks_of_frames() {
    let d = deck_with(Config { tracks: 1, rate: 48000, ..Config::default() });
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    for _ in 0..100 {
        d.advance(480);
    }
    must(&d, transport(Mode::Stop));
    assert_eq!(d.takes()[0].length, 48000, "100 blocks of 480 frames at 48 kHz");
    must(&d, transport(Mode::Rew));
    for _ in 0..110 {
        // 1× for the first 2 s: 1 s back takes 100 blocks
        d.advance(480);
    }
    let s = d.seen();
    assert_eq!((s.mode, s.position), (Mode::Stop, 0));
}

#[test]
fn advance_at() {
    let d = new_test();
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    d.advance_at(10, false, 0); // cueing: the position waits
    d.advance_at(10, false, 0);
    assert_eq!((d.seen().position, d.takes()[0].length), (0, 0), "while cueing");
    d.advance_at(10, true, 0); // rolling from the callback's clock
    d.advance_at(10, true, 10);
    d.advance_at(10, true, 30); // a jump in the clock (frames lost) is taken as it is
    assert_eq!(d.seen().position, 40, "after clocked blocks up to 30+10");
    assert_eq!(d.takes()[0].length, 40);
    assert_eq!(d.with_audio(|a| a.tapes[&1].len()), 3, "recorded at the 3 clocked blocks");
    must(&d, transport(Mode::Stop));
    d.advance_at(10, true, 999); // a late clocked block after STOP: ignored
    assert_eq!(d.seen().position, 40);
}

/// A jump while rolling on the callback's clock (locate or RTZ during PLAY): the blocks the
/// callback already played at the old position mustn't take the counter back there.
#[test]
fn jump_while_clocked() {
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        takes: vec![Take { length: 1000, marks: vec![500], ..Take::default() }],
        ..Config::default()
    });
    must(&d, transport(Mode::Play));
    d.advance_at(10, true, 0);
    d.advance_at(10, true, 10);
    must(&d, Command::Locate { dir: 1 });
    d.advance_at(10, true, 20); // played before the jump
    assert_eq!(d.seen().position, 500, "the jump stands");
    d.advance_at(10, false, 0); // the backend cues the new position
    assert_eq!(d.seen().position, 500);
    d.advance_at(10, true, 500); // and rolls from it
    assert_eq!((d.seen().position, d.seen().mode), (510, Mode::Play));
    must(&d, Command::Rtz);
    d.advance_at(10, true, 510);
    assert_eq!(d.seen().position, 0, "RTZ too");
    d.advance_at(10, true, 0);
    assert_eq!(d.seen().position, 10);
}

/// Jumps that wind (`docs/locate.md`): a 600 s take, marks at 10, 100 and 400 s.
fn winding() -> Deck<TestAudio> {
    deck_with(Config {
        tracks: 1,
        rate: 100,
        takes: vec![Take {
            length: 600 * SEC,
            marks: vec![10 * SEC, 100 * SEC, 400 * SEC],
            ..Take::default()
        }],
        locate: Some(Locate { near: 2.0, far: 8.0 }),
        ..Config::default()
    })
}

/// Blocks until the locate is there, and how many (they're 10 ms each); it only ever goes on
/// toward the target.
fn arrive(d: &Deck<TestAudio>) -> i64 {
    let to = d.seen().winding_to.expect("winding").position;
    let mut n = 0;
    while d.seen().winding_to.is_some() {
        let was = (d.seen().position - to).abs();
        advance(d, 1);
        assert!((d.seen().position - to).abs() <= was, "toward {to}");
        n += 1;
        assert!(n < 100 * SEC, "never there");
    }
    assert_eq!(d.seen().position, to);
    n
}

#[test]
fn locate_winds() {
    let d = winding();
    must(&d, Command::Locate { dir: 1 });
    let s = d.seen();
    assert_eq!((s.mode, s.position), (Mode::Ff, 0), "it's on its way, not there");
    assert_eq!(s.winding_to, Some(WindingTo { position: 10 * SEC, play: false }));
    let near = arrive(&d);
    assert!((2 * SEC..3 * SEC).contains(&near), "{near}");
    assert_eq!(d.seen().mode, Mode::Stop);
    must(&d, Command::Go { to: Target::End, then: Then::Play, mark: None });
    let far = arrive(&d);
    assert!((6 * SEC..8 * SEC).contains(&far), "{far}");
    assert_eq!(d.seen().mode, Mode::Stop, "the end always stops");
    must(&d, Command::Rtz);
    assert_eq!(d.seen().mode, Mode::Rew);
    assert!(arrive(&d) < 8 * SEC);
    // Nothing takes longer than playing there would, and nothing over far.
    let l = Locate { near: 2.0, far: 8.0 };
    assert_eq!((l.seconds(0.0), l.seconds(0.5)), (0.0, 0.5));
    assert!(l.seconds(24.0 * 3600.0) < 8.0);
    // From PLAY it plays on there.
    must(&d, transport(Mode::Play));
    must(&d, Command::Locate { dir: 1 });
    assert_eq!(d.seen().winding_to, Some(WindingTo { position: 10 * SEC, play: true }));
    advance(&d, 1);
    assert_eq!(d.with_audio(|a| a.last.clone()), [Source::Wind], "shown and not heard on the way");
    arrive(&d);
    assert_eq!(d.seen().mode, Mode::Play);
}

/// The controls on the way: they're at once.
#[test]
fn locate_on_the_way() {
    let d = winding();
    must(&d, Command::Locate { dir: 1 });
    advance(&d, 50);
    // PLAY: play on arrival, however often it's pressed. REC is refused.
    must(&d, transport(Mode::Play));
    must(&d, transport(Mode::Play));
    assert_eq!(d.command(transport(Mode::Rec)), Err(Refusal::Locating));
    assert_eq!(d.seen().winding_to, Some(WindingTo { position: 10 * SEC, play: true }));
    // Another mark: from where it was going, so two presses are two marks; and it still plays.
    must(&d, Command::Locate { dir: 1 });
    assert_eq!(d.seen().winding_to, Some(WindingTo { position: 100 * SEC, play: true }));
    must(&d, Command::Locate { dir: -1 });
    assert_eq!(d.seen().winding_to, Some(WindingTo { position: 10 * SEC, play: true }));
    must(&d, Command::Go { to: Target::Mark, then: Then::Stop, mark: Some(3) });
    assert_eq!(d.seen().winding_to, Some(WindingTo { position: 400 * SEC, play: false }));
    advance(&d, 100);
    // STOP: where it is.
    let at = d.seen().position;
    must(&d, transport(Mode::Stop));
    advance(&d, 50);
    let s = d.seen();
    assert_eq!((s.mode, s.position, s.winding_to), (Mode::Stop, at, None));
    assert!(at > 0 && at < 400 * SEC);
    // Past the end, no next mark: refused, and it winds on.
    must(&d, Command::Go { to: Target::End, then: Then::Stop, mark: None });
    assert_eq!(d.command(Command::Locate { dir: 1 }), Err(Refusal::NoMark));
    assert!(d.seen().winding_to.is_some());
    // REW by hand takes over; so does playing here.
    must(&d, transport(Mode::Rew));
    assert_eq!((d.seen().mode, d.seen().winding_to), (Mode::Rew, None));
    must(&d, Command::Go { to: Target::Mark, then: Then::Stop, mark: Some(3) });
    must(&d, Command::Go { to: Target::Here, then: Then::Play, mark: None });
    assert_eq!((d.seen().mode, d.seen().winding_to), (Mode::Play, None));
}

/// Still at once: a nudge, a mark's audition, and auto punch's return to its pre-roll.
#[test]
fn at_once_where_jumps_wind() {
    let d = winding();
    must(&d, Command::Nudge { by_ms: 1000 });
    assert_eq!((d.seen().position, d.seen().mode), (SEC, Mode::Stop));
    must(&d, Command::Trim { mark: 2, by_ms: 0, ms: 500, quiet: false, before: false });
    assert_eq!((d.seen().position, d.seen().mode), (100 * SEC, Mode::Play));
    must(&d, transport(Mode::Stop));
    must(&d, Command::PunchPre);
    must(&d, Command::Arm { track: 0, on: true });
    must(&d, Command::Locate { dir: 1 });
    advance(&d, 100);
    must(&d, Command::Punch);
    let s = d.seen();
    assert_eq!((s.position, s.mode, s.winding_to), (95 * SEC, Mode::Play, None));
}

/// On the callback's clock: a block it played before the jump doesn't move the tape, and it
/// cues at the mark and plays from there.
#[test]
fn locate_winds_while_clocked() {
    let d = winding();
    must(&d, transport(Mode::Play));
    d.advance_at(10, true, 0);
    must(&d, Command::Locate { dir: 1 });
    d.advance_at(10, true, 10);
    assert!(d.seen().position < SEC);
    while d.seen().winding_to.is_some() {
        d.advance_at(10, false, 0);
    }
    assert_eq!((d.seen().position, d.seen().mode), (10 * SEC, Mode::Play));
    d.advance_at(10, false, 0);
    assert_eq!(d.seen().position, 10 * SEC, "cueing");
    d.advance_at(10, true, 10 * SEC);
    assert_eq!(d.seen().position, 10 * SEC + 10);
}

#[test]
fn wind_ramp() {
    let long = || vec![Take { length: 100 * 3600, ..Take::default() }];
    let d = deck_with(Config { tracks: 1, rate: 100, takes: long(), ..Config::default() });
    must(&d, transport(Mode::Ff));
    let at = |d: &Deck<TestAudio>| d.seen().position as f64 / SEC as f64;
    advance(&d, 200); // 2 s at 1×
    assert_eq!(at(&d), 2.0, "1× at first");
    advance(&d, 500); // the ramp: 1× to 8× over 5 s, 22.5 s of tape
    let p = at(&d);
    assert!((24.0..=25.0).contains(&p), "after the ramp: at {p} s, want about 24.5");
    let before = at(&d);
    advance(&d, 100); // top speed
    let v = at(&d) - before;
    assert!((7.9..=8.1).contains(&v), "top speed {v}×, want 8×");
    must(&d, transport(Mode::Stop));
    must(&d, transport(Mode::Rew));
    let before = at(&d);
    advance(&d, 100);
    let v = before - at(&d);
    assert!((0.99..=1.01).contains(&v), "REW starts again at {v}×, want 1×");

    let wind =
        Wind { start_speed: 2.0, start_seconds: 1.0, ramp_seconds: 0.0, top_speed: 4.0, ..Wind::default() };
    let slow = deck_with(Config { tracks: 1, rate: 100, takes: long(), wind, ..Config::default() });
    must(&slow, transport(Mode::Ff));
    advance(&slow, 200); // 1 s at 2×, then 4× at once
    assert_eq!(at(&slow), 6.0);
}

#[test]
fn arm_all() {
    let d = new_test();
    must(&d, Command::ArmAll { on: true });
    assert!(d.seen().tracks.iter().all(|t| t.armed));
    must(&d, transport(Mode::Rec));
    assert_eq!(d.command(Command::ArmAll { on: false }), Err(Refusal::Recording));
    must(&d, transport(Mode::Stop));
    must(&d, Command::ArmAll { on: false });
    must(&d, Command::Safe { on: true });
    assert_eq!(d.command(Command::ArmAll { on: true }), Err(Refusal::Safe));
    assert!(d.seen().tracks.iter().all(|t| !t.armed));
}

#[test]
fn clip_threshold() {
    let d = new_test();
    d.with_audio(|a| (a.input[0], a.input[1]) = (-0.5, -0.05));
    must(&d, arm(0, true));
    must(&d, arm(1, true));
    advance(&d, 1);
    let s = d.seen();
    assert_eq!((s.tracks[0].clipped, s.tracks[1].clipped), (false, true), "latches at -0.1 dBFS and above");
}

/// The log says what happened: a refused FF during REC doesn't say recording stopped.
#[test]
fn log_lines() {
    let term = Term::default();
    let d = deck_with(Config { tracks: 4, rate: 100, log: Some(term.log()), ..Config::default() });
    must(&d, arm(0, true));
    must(&d, arm(2, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 150);
    assert_eq!(d.command(transport(Mode::Ff)), Err(Refusal::Recording));
    must(&d, arm(1, true));
    advance(&d, 50);
    must(&d, arm(0, false));
    must(&d, transport(Mode::Play));
    must(&d, transport(Mode::Rec));
    must(&d, transport(Mode::Stop));
    must(&d, Command::NewTake);
    let lines: Vec<String> = term.text().lines().map(|l| l[9..].to_string()).collect();
    assert_eq!(
        lines,
        [
            "take01: recording tracks 1, 3 from 0:00:00.0",
            "take01: track 2 punched in at 0:00:01.5",
            "take01: track 1 punched out at 0:00:02.0",
            "take01: punched out at 0:00:02.0",
            "take01: recording tracks 2, 3 from 0:00:02.0",
            "take01: stopped recording at 0:00:02.0",
            "take02: new take",
        ]
    );
}

/// "Previous" skips a mark the counter is within 1 s past, so pressing it again soon after a
/// jump while rolling goes back another mark, not to the same one.
#[test]
fn previous_skips_a_mark_just_passed() {
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        takes: vec![Take { length: 1000, marks: vec![400, 600], ..Take::default() }],
        ..Config::default()
    });
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Locate { dir: 1 }); // at 6 s
    must(&d, transport(Mode::Play));
    advance(&d, 90); // 6.9 s: within 1 s of the mark
    must(&d, Command::Locate { dir: -1 });
    assert_eq!(d.seen().position, 4 * SEC);
    must(&d, Command::Locate { dir: 1 });
    advance(&d, 110); // 7.1 s: past it
    must(&d, Command::Locate { dir: -1 });
    assert_eq!(d.seen().position, 6 * SEC);
}

/// Marks closer than 0.1 s to one already there are dropped.
#[test]
fn marks_merge_within_a_tenth() {
    let d = recorded(10 * SEC);
    must(&d, transport(Mode::Play));
    advance(&d, 100);
    must(&d, Command::Mark); // 1 s
    advance(&d, 9);
    must(&d, Command::Mark); // 1.09 s: merged
    advance(&d, 2);
    must(&d, Command::Mark); // 1.11 s: kept
    assert_eq!(d.seen().marks, [SEC, 111]);
}

/// Each client sees every peak, and who's connected.
#[test]
fn clients() {
    let d = deck_with(Config { tracks: 2, rate: 100, ..Config::default() });
    let tty = d.connect(Role::Tty).unwrap();
    must(&d, arm(0, true));
    advance(&d, 1);
    assert_eq!(d.seen().tracks[0].peak_db, -10.0);
    assert_eq!(d.seen().tracks[0].peak_db, SILENCE_DB as f32, "reset for the deck server");
    let t = d.state(tty);
    assert_eq!(t.tracks[0].peak_db, -10.0, "the terminal still has its own");
    assert_eq!(t.clients, [Role::Deck, Role::Tty]);
    assert_eq!(d.state(tty).tracks[0].peak_db, SILENCE_DB as f32);
    d.disconnect(tty);
    assert_eq!(d.seen().clients, [Role::Deck]);
    for _ in 1..MAX_CLIENTS {
        d.connect(Role::Script).unwrap();
    }
    assert_eq!(d.connect(Role::Script), Err(Refusal::Busy));
}

/// DISARM remembers the tracks it disarmed and REARM puts exactly those back; the same for
/// mutes; nothing remembered is refused (step 16).
#[test]
fn arm_and_mute_memories() {
    let d = new_test();
    assert_eq!(d.command(Command::Rearm), Err(Refusal::NothingRemembered));
    must(&d, arm(1, true));
    must(&d, arm(4, true));
    must(&d, Command::ArmAll { on: false });
    let s = d.seen();
    assert_eq!((s.arm_memory, s.tracks.iter().filter(|t| t.armed).count()), (2, 0));
    // An ARM ALL off with nothing armed keeps what's remembered.
    must(&d, Command::ArmAll { on: false });
    must(&d, Command::Rearm);
    let armed: Vec<bool> = d.seen().tracks.iter().map(|t| t.armed).collect();
    assert_eq!(armed, [false, true, false, false, true, false, false, false], "exactly those");
    assert_eq!(d.seen().arm_memory, 0, "used: forgotten");
    // Arming by hand forgets what DISARM put away: its selection is stale.
    must(&d, Command::ArmAll { on: false });
    assert_eq!(d.seen().arm_memory, 2);
    must(&d, arm(6, true));
    assert_eq!(d.seen().arm_memory, 0);
    must(&d, arm(6, false));
    assert_eq!(d.command(Command::Rearm), Err(Refusal::NothingRemembered));
    must(&d, Command::ArmAll { on: false });
    assert_eq!(d.seen().arm_memory, 0, "nothing armed: nothing to remember");
    must(&d, arm(1, true));
    must(&d, arm(4, true));
    must(&d, Command::Safe { on: true });
    assert_eq!(d.command(Command::Rearm), Err(Refusal::Safe));
    must(&d, Command::Safe { on: false });
    must(&d, transport(Mode::Rec));
    assert_eq!(d.command(Command::Rearm), Err(Refusal::Recording));
    must(&d, transport(Mode::Stop));

    // Mutes, at any time: REC included.
    assert_eq!(d.command(Command::Remute), Err(Refusal::NothingRemembered));
    must(&d, Command::Mute { track: 2, on: true });
    must(&d, transport(Mode::Rec));
    must(&d, Command::MuteAll { on: false });
    assert_eq!(d.seen().mute_memory, 1);
    assert!(d.seen().tracks.iter().all(|t| !t.muted));
    must(&d, Command::Remute);
    assert!(d.seen().tracks[2].muted && d.seen().tracks.iter().filter(|t| t.muted).count() == 1);
    assert_eq!(d.seen().mute_memory, 0, "used: forgotten");
    // Unmuting the last muted track by hand forgets too: the button goes back to MUTE ALL.
    must(&d, Command::MuteAll { on: false });
    must(&d, Command::Mute { track: 5, on: true });
    must(&d, Command::Mute { track: 5, on: false });
    assert_eq!(d.seen().mute_memory, 0);
    must(&d, Command::Mute { track: 2, on: true });
    must(&d, Command::MuteAll { on: false });
    must(&d, transport(Mode::Stop));
    assert_eq!(d.mutes().1, [2]);
    d.remember_mutes(vec![0, 99]);
    assert_eq!(d.mutes().1, [0], "a track the deck hasn't is dropped");

    // ARM ALL's selection isn't a hand-made one: DISARM after it remembers nothing, so the
    // button says ARM ALL again (the user's report). The same for MUTE ALL.
    let d = new_test();
    must(&d, Command::ArmAll { on: true });
    must(&d, Command::ArmAll { on: false });
    assert_eq!(d.seen().arm_memory, 0);
    must(&d, Command::MuteAll { on: true });
    must(&d, Command::MuteAll { on: false });
    assert_eq!(d.seen().mute_memory, 0);
    // ARM ALL, then one taken out by hand: that's a selection, remembered.
    must(&d, Command::ArmAll { on: true });
    must(&d, arm(0, false));
    must(&d, Command::ArmAll { on: false });
    assert_eq!(d.seen().arm_memory, 7);
    must(&d, Command::Rearm);
    must(&d, Command::ArmAll { on: false });
    assert_eq!(d.seen().arm_memory, 7, "REARM brings back the hand-made selection, still worth remembering");
}

/// Auto input on plain PLAY (on to begin with): an armed track plays from tape while rolling
/// outside REC, its input in STOP; off, its input always.
#[test]
fn auto_input_on_play() {
    let d = recorded(10 * SEC);
    let armed_src = |d: &Deck<TestAudio>| d.with_audio(|a| a.last[0]);
    assert!(d.seen().auto_input);
    must(&d, Command::AutoInput { on: false });
    must(&d, arm(0, true));
    must(&d, transport(Mode::Play));
    advance(&d, 1);
    assert_eq!(armed_src(&d), Source::Input, "off: on its input");
    must(&d, Command::AutoInput { on: true });
    assert!(d.seen().auto_input);
    advance(&d, 1);
    assert_eq!(armed_src(&d), Source::Tape, "on: from tape in PLAY");
    must(&d, transport(Mode::Rec));
    advance(&d, 1);
    assert_eq!(armed_src(&d), Source::Record);
    must(&d, transport(Mode::Play));
    advance(&d, 1);
    assert_eq!(armed_src(&d), Source::Tape, "punched out: from tape again");
    must(&d, transport(Mode::Stop));
    advance(&d, 1);
    assert_eq!(armed_src(&d), Source::Input, "stopped: on its input");
}

/// The backend is told which tracks are heard from their inputs whenever that changes, and only
/// then: arming, AUTO INPUT's tape in PLAY, a punch in and out.
#[test]
fn says_which_tracks_are_live() {
    let d = recorded(10 * SEC);
    let told =
        |d: &Deck<TestAudio>| d.with_audio(|a| a.live.iter().map(|l| l[..2].to_vec()).collect::<Vec<_>>());
    advance(&d, 2);
    assert_eq!(told(&d), Vec::<Vec<bool>>::new(), "none live: nothing to say");
    must(&d, arm(1, true));
    advance(&d, 3);
    assert_eq!(told(&d), [[false, true]]);
    must(&d, Command::AutoInput { on: true });
    must(&d, transport(Mode::Play));
    advance(&d, 1);
    must(&d, transport(Mode::Rec));
    advance(&d, 1);
    must(&d, transport(Mode::Stop));
    advance(&d, 1);
    must(&d, arm(1, false));
    advance(&d, 1);
    assert_eq!(told(&d), [[false, true], [false, false], [false, true], [false, false]]);
}

/// A clip latches only from an input (armed, or recording): tape playing back hot never does.
#[test]
fn only_inputs_latch_clips() {
    let d = recorded(10 * SEC);
    d.with_audio(|a| a.input[0] = 0.0); // an input at full scale
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 5);
    must(&d, transport(Mode::Stop));
    must(&d, arm(0, false));
    must(&d, Command::ClearClips);
    assert!(!d.seen().tracks[0].clipped);
    must(&d, Command::AutoInput { on: false }); // armed in PLAY, it's on its input
    must(&d, Command::Rtz);
    must(&d, transport(Mode::Play));
    advance(&d, 5);
    let s = d.seen();
    assert!(s.tracks[0].peak_db >= 0.0, "the tape plays back at full scale");
    assert!(!s.tracks[0].clipped, "but doesn't latch");
    must(&d, arm(0, true));
    advance(&d, 1);
    assert!(d.seen().tracks[0].clipped, "the input does");
}

/// A store that keeps what it's told: ("mark" or "unmark", position).
struct LogStore(Arc<Mutex<Vec<(&'static str, i64)>>>);

impl Store for LogStore {
    fn mark(&mut self, _take: u32, pos: i64) -> Result<(), String> {
        self.0.lock().unwrap().push(("mark", pos));
        Ok(())
    }

    fn unmark(&mut self, _take: u32, pos: i64) -> Result<(), String> {
        self.0.lock().unwrap().push(("unmark", pos));
        Ok(())
    }
}

/// Each mix's peak in the state (docs/screen.md): a backend that measures none (this one, as the
/// simulation) has the deck work it out from the tracks on tape, at their gains, by their
/// power; what isn't heard leaves it, and so does the output turned off.
#[test]
fn mix_peaks_from_the_tracks() {
    let d = new_test();
    let peak = |d: &Deck<TestAudio>| d.seen().mix_peaks[0] as f64;
    assert_eq!(d.seen().mix_peaks.len(), 1, "one mix, the control room's");
    // Record tracks 1 and 2 (inputs at -10 and -11 dB), then play them back.
    must(&d, arm(0, true));
    must(&d, arm(1, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 40);
    must(&d, transport(Mode::Stop));
    must(&d, arm(0, false));
    must(&d, arm(1, false));
    must(&d, Command::Rtz);
    d.seen();
    assert_eq!(peak(&d), SILENCE_DB, "stopped: nothing goes out");
    must(&d, transport(Mode::Play));
    advance(&d, 5);
    // At 0 dB in the middle, each side is -3 dB: about -13 and -14 dB, by their power.
    let both = 10.0 * (10f64.powf(-1.3) + 10f64.powf(-1.4)).log10();
    assert!((peak(&d) - both).abs() < 0.02, "{} against {both}", peak(&d));
    must(&d, Command::Mute { track: 0, on: true });
    advance(&d, 5);
    assert!((peak(&d) + 14.0).abs() < 0.02, "track 1 muted: track 2 alone");
    must(&d, Command::MixOut { name: "CONTROL ROOM".into(), db: -6.0 });
    advance(&d, 5);
    assert!((peak(&d) + 20.0).abs() < 0.02, "the output 6 dB down");
    must(&d, Command::MixOut { name: "CONTROL ROOM".into(), db: MIX_OFF_DB });
    advance(&d, 5);
    assert_eq!(peak(&d), SILENCE_DB, "the output off");
}

/// A line a store was told: what, the position, and a note's text.
type Told = (&'static str, i64, String);

/// A store that keeps every line it's told.
struct NoteStore(Arc<Mutex<Vec<Told>>>);

impl Store for NoteStore {
    fn mark(&mut self, _take: u32, pos: i64) -> Result<(), String> {
        self.0.lock().unwrap().push(("mark", pos, String::new()));
        Ok(())
    }

    fn unmark(&mut self, _take: u32, pos: i64) -> Result<(), String> {
        self.0.lock().unwrap().push(("unmark", pos, String::new()));
        Ok(())
    }

    fn note(&mut self, _take: u32, pos: i64, note: &str) -> Result<(), String> {
        self.0.lock().unwrap().push(("note", pos, note.into()));
        Ok(())
    }
}

/// Notes on marks (docs/screen.md): set by the mark's number, cleaned, in the state beside the
/// marks; a TRIM takes a mark's note along, an UNMARK removes it.
#[test]
fn mark_notes() {
    let stored = Arc::new(Mutex::new(Vec::new()));
    let d = deck_with(Config {
        tracks: 1,
        rate: 1000,
        store: Some(Box::new(NoteStore(stored.clone()))),
        takes: vec![Take { length: 2000, marks: vec![500, 1000], ..Take::default() }],
        ..Config::default()
    });
    let note = |mark, text: &str| Command::MarkNote { mark, text: text.into() };
    assert!(d.seen().notes.is_empty(), "no notes: none in the state");
    assert_eq!(d.command(note(3, "x")), Err(Refusal::NotOnMark));
    assert_eq!(d.command(note(0, "x")), Err(Refusal::NotOnMark));
    must(&d, note(2, "  chorus\t 2 "));
    assert_eq!(d.seen().notes, ["", "chorus 2"]);
    must(&d, note(2, "chorus 2")); // the same: nothing written
    must(&d, note(1, "")); // none already: nothing written
    assert_eq!(*stored.lock().unwrap(), [("note", 1000, "chorus 2".to_string())]);
    // At any time, REC included.
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    must(&d, note(1, "verse"));
    must(&d, transport(Mode::Stop));
    assert_eq!(d.seen().notes, ["verse", "chorus 2"]);
    // TRIM moves mark 2 by 100 ms: its note goes with it.
    stored.lock().unwrap().clear();
    must(&d, Command::Trim { mark: 2, by_ms: 100, ms: 0, quiet: false, before: false });
    assert_eq!(d.seen().marks, [500, 1100]);
    assert_eq!(d.seen().notes, ["verse", "chorus 2"]);
    assert_eq!(
        *stored.lock().unwrap(),
        [
            ("unmark", 1000, String::new()),
            ("mark", 1100, String::new()),
            ("note", 1100, "chorus 2".to_string()),
            ("note", 1000, String::new()),
        ]
    );
    // UNMARK on mark 1: its note goes; a mark made there again has none.
    stored.lock().unwrap().clear();
    must(&d, Command::Rtz);
    must(&d, Command::Locate { dir: 1 });
    must(&d, Command::Unmark);
    assert_eq!(d.seen().notes, ["chorus 2"]);
    must(&d, Command::Mark);
    assert_eq!(d.seen().notes, ["", "chorus 2"]);
    assert_eq!(
        *stored.lock().unwrap(),
        [("unmark", 500, String::new()), ("note", 500, String::new()), ("mark", 500, String::new())]
    );
    // An empty note removes it, and with none left the state has none.
    must(&d, note(2, " "));
    assert!(d.seen().notes.is_empty());
}

/// TRIM (docs/trim.md): a mark moved by milliseconds, kept 0.1 s from its neighbours and within
/// the recording, then an audition from it that comes back to it, stopped.
#[test]
fn trim() {
    let stored = Arc::new(Mutex::new(Vec::new()));
    let d = deck_with(Config {
        tracks: 1,
        rate: 1000,
        store: Some(Box::new(LogStore(stored.clone()))),
        takes: vec![Take { length: 2000, marks: vec![500, 1000], ..Take::default() }],
        ..Config::default()
    });
    let trim = |mark, by_ms, ms| Command::Trim { mark, by_ms, ms, quiet: false, before: false };
    assert_eq!(d.command(trim(3, 0, 0)), Err(Refusal::NotOnMark), "no mark 3");
    assert_eq!(d.command(trim(0, 0, 0)), Err(Refusal::NotOnMark));

    // Moved, with nothing played: stopped on it, the store told.
    must(&d, trim(1, -50, 0));
    let s = d.seen();
    assert_eq!((s.marks, s.position, s.mode), (vec![450, 1000], 450, Mode::Stop));
    assert_eq!(*stored.lock().unwrap(), [("unmark", 500), ("mark", 450)], "a move: unmark, then mark");

    // The audition: 100 ms from the mark, then back to it.
    must(&d, trim(1, 5, 100));
    assert_eq!((d.seen().marks[0], d.seen().mode), (455, Mode::Play));
    advance(&d, 99);
    assert_eq!((d.seen().position, d.seen().mode), (554, Mode::Play));
    advance(&d, 1);
    assert_eq!((d.seen().position, d.seen().mode), (455, Mode::Stop), "back on the mark");

    // Not past the neighbour, nor within 0.1 s of it; not past the ends.
    must(&d, trim(1, 10_000, 0));
    assert_eq!(d.seen().marks, [900, 1000]);
    let n = stored.lock().unwrap().len();
    must(&d, trim(2, -10_000, 0));
    assert_eq!(d.seen().marks, [900, 1000], "already as near as it goes");
    assert_eq!(stored.lock().unwrap().len(), n, "nothing written when it doesn't move");
    must(&d, trim(2, 10_000, 0));
    assert_eq!(d.seen().marks, [900, 2000], "the end of the recording");
    must(&d, trim(1, -10_000, 0));
    assert_eq!(d.seen().marks, [0, 2000]);

    // Another move of the transport ends an audition: stopped, then PLAY rolls on past it.
    must(&d, trim(1, 0, 50));
    advance(&d, 10);
    must(&d, transport(Mode::Stop));
    must(&d, transport(Mode::Play));
    advance(&d, 60);
    assert_eq!((d.seen().position, d.seen().mode), (70, Mode::Play));
    // A new trim during an audition starts another.
    must(&d, trim(1, 0, 50));
    advance(&d, 20);
    must(&d, trim(1, 10, 50));
    advance(&d, 50);
    assert_eq!((d.seen().position, d.seen().mode), (10, Mode::Stop));

    // before: up to the mark, stopping on it, and back on it.
    must(&d, Command::Trim { mark: 1, by_ms: 0, ms: 5, quiet: false, before: true });
    assert_eq!((d.seen().position, d.seen().mode), (5, Mode::Play));
    advance(&d, 4);
    assert_eq!((d.seen().position, d.seen().mode), (9, Mode::Play));
    advance(&d, 1);
    assert_eq!((d.seen().position, d.seen().mode), (10, Mode::Stop), "on the mark");
    // Nothing before zero to play: it stops there.
    must(&d, Command::Trim { mark: 1, by_ms: -10_000, ms: 5, quiet: false, before: true });
    assert_eq!((d.seen().position, d.seen().mode), (0, Mode::Stop));
    must(&d, trim(1, 10, 0));

    // PRE's frozen points follow their marks.
    must(&d, transport(Mode::Stop));
    must(&d, trim(1, 0, 0));
    must(&d, arm(0, true));
    must(&d, Command::PunchPre);
    assert_eq!((d.seen().punch.in_point, d.seen().punch.out_point), (10, Some(2000)));
    must(&d, trim(1, 20, 0));
    must(&d, trim(2, -500, 0));
    assert_eq!((d.seen().punch.in_point, d.seen().punch.out_point), (30, Some(1500)));

    must(&d, transport(Mode::Rec));
    assert_eq!(d.command(trim(1, 0, 0)), Err(Refusal::Recording));
}

/// TRIM's quiet (docs/trim.md): f moves the mark to the middle of the quiet stretch nearest it,
/// on the armed tracks (else the ones heard); it stays when it's in the quiet already, when
/// there's no gap, and when the take can't be read.
#[test]
fn trim_into_the_quiet() {
    let d = deck_with(Config {
        tracks: 4,
        rate: 1000,
        takes: vec![Take { length: 3000, marks: vec![500, 1500, 1650], ..Take::default() }],
        ..Config::default()
    });
    let quiet = |mark| Command::Trim { mark, by_ms: 0, ms: 0, quiet: true, before: false };
    must(&d, quiet(1));
    assert_eq!(d.seen().marks[0], 500, "nothing to read: it stays");

    // A pause from 600 to 700: windows of 20 ms wholly in it are centred from 610 to 690.
    d.with_audio(|a| a.gaps = vec![(600, 700)]);
    must(&d, arm(2, true));
    must(&d, quiet(1));
    assert_eq!((d.seen().marks[0], d.seen().position), (650, 650), "into the middle of the pause");
    must(&d, quiet(1));
    assert_eq!(d.seen().marks[0], 650, "in the quiet already: it stays");
    // The nearest of two pauses; the neighbour at 1650 bounds the search (0.1 s from it).
    d.with_audio(|a| a.gaps = vec![(1100, 1200), (1400, 1450), (1700, 1800)]);
    must(&d, quiet(2));
    assert_eq!(d.seen().marks[1], 1425);
    // No gap within 0.25 s: it stays.
    d.with_audio(|a| a.gaps = vec![(2900, 2950)]);
    must(&d, quiet(3));
    assert_eq!(d.seen().marks[2], 1650);
    // The armed track, else the ones heard.
    must(&d, arm(2, false));
    must(&d, Command::Mute { track: 0, on: true });
    must(&d, quiet(3));
    let asked = d.with_audio(|a| a.asked.clone());
    assert_eq!(asked[0], [2]);
    assert_eq!(asked.last().unwrap(), &[1, 2, 3]);
}

/// A track shows it has audio in the loaded take: from the take as loaded, from recording (not
/// from being armed, a rehearsal, or a new take), and from an import.
#[test]
fn shows_the_tracks_recorded() {
    let on = |d: &Deck<TestAudio>| d.seen().tracks.iter().map(|t| t.recorded).collect::<Vec<_>>();
    let takes = vec![
        Take { length: 500, recorded: vec![false, true], ..Take::default() },
        Take { id: 2, ..Take::default() },
    ];
    let d = deck_with(Config { tracks: 4, rate: 100, takes, ..Config::default() });
    assert_eq!(on(&d), [false, true, false, false]);

    must(&d, Command::LoadTake { take: 2 });
    must(&d, arm(2, true));
    advance(&d, 5);
    must(&d, Command::Rehearse { on: true });
    must(&d, transport(Mode::Play));
    advance(&d, 5);
    must(&d, transport(Mode::Stop));
    assert_eq!(on(&d), [false; 4], "armed, rolling or rehearsing records nothing");

    must(&d, transport(Mode::Rec));
    advance(&d, 5);
    must(&d, transport(Mode::Stop));
    assert_eq!(on(&d), [false, false, true, false]);

    d.take_grew(2, 800, &[0, 3]);
    assert_eq!(on(&d), [true, false, true, true]);
    assert_eq!(d.takes()[1].length, 800);

    must(&d, Command::LoadTake { take: 1 });
    assert_eq!(on(&d), [false, true, false, false]);
    must(&d, Command::NewTake);
    assert_eq!(on(&d), [false; 4]);
}

/// A store that keeps passes and reverts: each one begun, and what REVERT is answered with.
struct PassStore {
    passes: Arc<Mutex<Vec<u32>>>,
    answer: Result<Reverted, String>,
}

impl Store for PassStore {
    fn mark(&mut self, _take: u32, _pos: i64) -> Result<(), String> {
        Ok(())
    }

    fn unmark(&mut self, _take: u32, _pos: i64) -> Result<(), String> {
        Ok(())
    }

    fn pass(&mut self, take: u32) {
        self.passes.lock().unwrap().push(take);
    }

    fn revert(&mut self, _take: u32) -> Result<Reverted, String> {
        self.answer.clone()
    }
}

/// REVERT (docs/revert.md): the last recording, while stopped with SAFE off; the take as the
/// store has it after.
#[test]
fn revert() {
    let passes = Arc::new(Mutex::new(Vec::new()));
    let answer = Ok(Reverted { files: vec!["01-A.2.wav".into()], length: 3 * SEC, recorded: vec![true] });
    let d = deck_with(Config {
        tracks: 2,
        rate: 100,
        store: Some(Box::new(PassStore { passes: passes.clone(), answer })),
        takes: vec![Take { id: 1, length: 3 * SEC, recorded: vec![true], ..Take::default() }],
        ..Config::default()
    });
    assert!(!d.seen().revert, "a take from the disk: nothing to revert");
    assert_eq!(d.command(Command::Revert), Err(Refusal::NothingToRevert));

    // REC with nothing armed records nothing, and isn't a recording.
    must(&d, transport(Mode::Rec));
    advance(&d, 10);
    assert!(!d.seen().revert);
    must(&d, transport(Mode::Stop));
    must(&d, Command::Rtz);

    // A punch on track 2, past the end.
    must(&d, arm(1, true));
    must(&d, transport(Mode::Play));
    advance(&d, 2 * SEC as usize);
    must(&d, transport(Mode::Rec));
    advance(&d, 2 * SEC as usize);
    assert_eq!(d.command(Command::Revert), Err(Refusal::Recording));
    must(&d, transport(Mode::Play)); // punched out
    assert_eq!(d.command(Command::Revert), Err(Refusal::Rolling));
    must(&d, transport(Mode::Stop));
    assert_eq!(*passes.lock().unwrap(), [1], "the one that recorded began a pass");
    let s = d.seen();
    assert_eq!((s.revert, s.take_length, s.tracks[1].recorded), (true, 4 * SEC, true));
    must(&d, Command::Safe { on: true });
    assert_eq!(d.command(Command::Revert), Err(Refusal::Safe));
    must(&d, Command::Safe { on: false });

    must(&d, Command::Revert);
    let s = d.seen();
    assert_eq!(
        (s.revert, s.take_length, s.tracks[1].recorded),
        (false, 3 * SEC, false),
        "as the store has it"
    );
    assert_eq!(d.command(Command::Revert), Err(Refusal::NothingToRevert), "one level");

    // An auto punch-in begins a pass at its in-point; an import after it ends what REVERT can do.
    must(&d, Command::PunchPre);
    must(&d, Command::Rehearse { on: false });
    must(&d, Command::Punch);
    advance(&d, 7 * SEC as usize);
    assert_eq!(passes.lock().unwrap().len(), 2, "the auto punch-in began one");
    must(&d, transport(Mode::Stop));
    assert!(d.seen().revert);
    d.take_grew(1, 3 * SEC, &[0]);
    assert!(!d.seen().revert);

    // Without a store, nothing is kept to revert.
    let d = new_test();
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 10);
    must(&d, transport(Mode::Stop));
    assert!(!d.seen().revert);
    assert_eq!(d.command(Command::Revert), Err(Refusal::NothingToRevert));
}

/// A recording is from the first track to record until none is (Warren, 2026-12-27, "REVERT only the
/// last punch"): an empty REC keeps the one before, each punch by hand is one, and those that
/// overlap are one together.
#[test]
fn a_recording_is_a_punch() {
    let passes = Arc::new(Mutex::new(Vec::new()));
    let answer = Ok(Reverted { files: vec!["01-A.wav".into()], length: SEC, recorded: vec![true] });
    let d = deck_with(Config {
        tracks: 3,
        rate: 100,
        store: Some(Box::new(PassStore { passes: passes.clone(), answer })),
        ..Config::default()
    });
    let begun = || passes.lock().unwrap().len();
    let punch = |track, on| {
        must(&d, arm(track, on));
        advance(&d, 50);
    };
    must(&d, transport(Mode::Rec));
    advance(&d, 50);
    assert_eq!((begun(), d.seen().revert), (0, false), "rolling, nothing armed");
    punch(0, true);
    assert_eq!((begun(), d.seen().revert), (1, true));
    punch(0, false);
    assert_eq!((begun(), d.seen().revert), (1, true), "out, and still there to take back");
    punch(0, true);
    punch(0, false);
    assert_eq!(begun(), 2, "the same track again");
    punch(1, true);
    punch(2, true);
    punch(1, false);
    assert_eq!(begun(), 3, "track 3 in before track 2 is out");
    punch(2, false);
    must(&d, transport(Mode::Stop));
    advance(&d, 10);

    // An empty REC after it takes nothing away.
    must(&d, transport(Mode::Rec));
    advance(&d, 50);
    must(&d, transport(Mode::Stop));
    assert_eq!((begun(), d.seen().revert), (3, true));

    // Armed from the start, REC to REC is two, though no block came between.
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 50);
    must(&d, transport(Mode::Stop));
    must(&d, transport(Mode::Rec));
    advance(&d, 50);
    assert_eq!(begun(), 5);
    must(&d, transport(Mode::Stop));
    must(&d, Command::Revert);
    assert!(!d.seen().revert, "one level");
}

/// A store that can't revert: the deck says why, and keeps what it has.
#[test]
fn revert_fails() {
    let answer = Err("still writing the recording: try again".to_string());
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        store: Some(Box::new(PassStore { passes: Arc::default(), answer })),
        ..Config::default()
    });
    must(&d, arm(0, true));
    must(&d, transport(Mode::Rec));
    advance(&d, 10);
    must(&d, transport(Mode::Stop));
    assert_eq!(
        d.command(Command::Revert),
        Err(Refusal::Other("still writing the recording: try again".into()))
    );
    let s = d.seen();
    assert_eq!((s.revert, s.take_length, s.tracks[0].recorded), (true, 10, true), "try again");
}

#[test]
fn takes_leave_for_the_trash_and_come_back() {
    let take = |id, length| Take { id, length, ..Take::default() };
    let d = deck_with(Config {
        tracks: 1,
        rate: 100,
        current: 3,
        takes: vec![take(1, 100), take(2, 200), take(3, 300), take(4, 0)],
        ..Config::default()
    });
    let ids = |d: &Deck<TestAudio>| d.takes().iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(d.drop_takes(&[3]), Err(Refusal::LoadedTake));
    assert_eq!(d.drop_takes(&[1, 9]), Err(Refusal::NoTake));
    must(&d, transport(Mode::Play));
    assert_eq!(d.drop_takes(&[1]), Err(Refusal::Rolling));
    must(&d, transport(Mode::Stop));
    assert_eq!(ids(&d), [1, 2, 3, 4], "a refusal takes nothing out");

    let gone = d.drop_takes(&[1, 2]).unwrap();
    assert_eq!(gone.iter().map(|t| (t.id, t.length)).collect::<Vec<_>>(), [(1, 100), (2, 200)]);
    assert_eq!(ids(&d), [3, 4]);
    let s = d.seen();
    assert_eq!((s.take, s.take_count, s.take_length), (3, 2, 300), "take03 still loaded");

    d.add_takes(vec![take(2, 200)]);
    d.add_takes(vec![take(2, 999)]);
    assert_eq!(ids(&d), [2, 3, 4], "back in its place, once");
    assert_eq!(d.seen().take, 3);
    must(&d, Command::LoadTake { take: 2 });
    assert_eq!(d.seen().take_length, 200);
    must(&d, Command::NewTake);
    assert_eq!(d.seen().take, 5, "numbers go on after the highest");
}

/// A deck on reels 1000 long at 100 a second, with takes of these (reel, length), on the last.
fn reels(takes: &[(u32, i64)]) -> Deck<TestAudio> {
    let takes: Vec<Take> = (takes.iter().zip(1..))
        .map(|(&(reel, length), id)| Take { id, reel, length, ..Take::default() })
        .collect();
    let current = takes.len() as u32;
    let d = deck_with(Config { tracks: 2, rate: 100, takes, current, reel: Some(1000), ..Config::default() });
    must(&d, Command::Arm { track: 0, on: true });
    d
}

fn left(d: &Deck<TestAudio>) -> (u32, i64) {
    let r = d.seen().reel.unwrap();
    (r.number, r.left)
}

const REC: Command = Command::Transport { mode: Mode::Rec };
const STOP: Command = Command::Transport { mode: Mode::Stop };

/// A reel's length is a DVD's, for 8 tracks of 24-bit, in minutes.
#[test]
fn a_reel_is_a_dvd() {
    let minutes = |rate: u32| reel_length(rate) / 60 / rate as i64;
    assert_eq!([48_000, 88_200, 96_000, 176_400, 192_000].map(minutes), [55, 30, 27, 15, 13]);
}

/// Only going further along uses a reel up: recording over a take doesn't, and still works on a
/// full one. Every take on it counts.
#[test]
fn recording_over_uses_no_tape() {
    let d = reels(&[(1, 500), (1, 300)]);
    assert_eq!(left(&d), (1, 200));
    must(&d, REC);
    d.advance(100);
    must(&d, STOP);
    assert_eq!(left(&d), (1, 200), "over the take");
    let d = reels(&[(1, 700), (1, 300)]);
    assert_eq!(left(&d), (1, 0));
    must(&d, REC);
    d.advance(100);
    must(&d, STOP);
    must(&d, Command::Go { to: Target::End, mark: None, then: Then::Stop });
    assert_eq!(d.command(REC), Err(Refusal::ReelFull), "on from its end");
    must(&d, Command::NewTake);
    assert_eq!(left(&d), (1, 0), "a new take is on the reel that's loaded");
    assert_eq!(d.command(REC), Err(Refusal::ReelFull));
    must(&d, Command::PunchPre);
    must(&d, Command::Punch); // PRE turns rehearsing on, which records nothing
    must(&d, STOP);
    must(&d, Command::Rehearse { on: false });
    assert_eq!(d.command(Command::Punch), Err(Refusal::ReelFull));
    assert_eq!(d.import_room(false), Err(Refusal::ReelFull));
    must(&d, Command::LoadTake { take: 1 });
    assert_eq!((d.import_room(false), d.import_room(true)), (Ok(Some(700)), Err(Refusal::ReelFull)));
}

/// The reel's end stops a recording at its last frame, within a block; after it, REC waits for a
/// new reel.
#[test]
fn a_recording_stops_at_the_end() {
    let d = reels(&[(1, 900), (1, 0)]);
    must(&d, REC);
    for _ in 0..5 {
        d.advance(30);
    }
    let s = d.seen();
    assert_eq!((s.mode, s.position, s.take_length, left(&d)), (Mode::Stop, 100, 100, (1, 0)));
    assert_eq!(d.with_audio(|a| a.spans.clone()), [(90, 100)], "the last block, to the end only");
    assert_eq!(d.command(REC), Err(Refusal::ReelFull));
    must(&d, Command::NewReel);
    assert_eq!((d.seen().take, left(&d)), (3, (2, 1000)));
    must(&d, REC);

    // At a block's edge too.
    let d = reels(&[(1, 900), (1, 0)]);
    must(&d, REC);
    for _ in 0..12 {
        d.advance(10);
    }
    assert_eq!((d.mode(), d.seen().position, left(&d)), (Mode::Stop, 100, (1, 0)));
}

/// Over a take on a full reel, a recording stops where the take ends, and so does PLAY: there's no
/// tape past it.
#[test]
fn an_overdub_stops_at_the_end() {
    let d = reels(&[(1, 700), (1, 300)]);
    must(&d, REC);
    for _ in 0..40 {
        d.advance(10);
    }
    assert_eq!((d.mode(), d.seen().position, d.seen().take_length), (Mode::Stop, 300, 300));
    must(&d, Command::Rtz);
    must(&d, Command::Transport { mode: Mode::Play });
    for _ in 0..40 {
        d.advance(10);
    }
    assert_eq!((d.mode(), d.seen().position), (Mode::Stop, 300));
    assert_eq!(d.command(REC), Err(Refusal::ReelFull));
    for mode in [Mode::Play, Mode::Ff] {
        assert_eq!(d.command(Command::Transport { mode }), Err(Refusal::TapeEnd));
    }
    must(&d, Command::Transport { mode: Mode::Rew });
    d.advance(10);
    assert!(d.seen().position < 300, "back from it");
}

/// FF goes over the whole reel, recorded on or not, and stops at its end; blank tape plays. REC
/// from the middle of it makes the take reach that far, and uses the tape before it.
#[test]
fn the_whole_reel_winds() {
    let ff = Command::Transport { mode: Mode::Ff };
    let wind = |d: &Deck<TestAudio>| {
        for _ in 0..400 {
            d.advance(10);
        }
    };
    // Nothing on it at all; after another take; and past a short take.
    for (takes, end) in [(&[(1, 0)][..], 1000), (&[(1, 400), (1, 0)], 600), (&[(1, 400), (1, 100)], 600)] {
        let d = reels(takes);
        must(&d, ff.clone());
        wind(&d);
        let s = d.seen();
        assert_eq!((s.mode, s.position), (Mode::Stop, end), "{takes:?}");
        assert_eq!(s.take_length, takes[takes.len() - 1].1, "winding records nothing");
        assert_eq!(d.command(ff.clone()), Err(Refusal::TapeEnd));
        assert_eq!(d.command(REC), Err(Refusal::ReelFull));
    }
    let d = reels(&[(1, 0)]);
    must(&d, ff);
    while d.seen().position < 200 {
        d.advance(10);
    }
    must(&d, Command::Transport { mode: Mode::Play });
    d.advance(50);
    assert_eq!(d.mode(), Mode::Play, "over blank tape");
    must(&d, STOP);
    let at = d.seen().position;
    must(&d, REC);
    d.advance(50);
    must(&d, STOP);
    let s = d.seen();
    assert_eq!((s.position, s.take_length, left(&d)), (at + 50, at + 50, (1, 1000 - at - 50)));
}

/// A reel is as long with 4 tracks as with 16, and recording on 1 of them uses what recording on
/// all of them does (Warren, 2026-12-27).
#[test]
fn a_reel_is_as_long_on_any_tracks() {
    for (tracks, armed) in [(4, 1), (4, 4), (8, 8), (16, 1), (16, 4), (16, 16), (24, 24)] {
        let takes = vec![Take { id: 1, reel: 1, ..Take::default() }];
        let reel = Some(reel_length(100));
        let d = deck_with(Config { tracks, rate: 100, takes, reel, ..Config::default() });
        for track in 0..armed {
            must(&d, Command::Arm { track, on: true });
        }
        must(&d, REC);
        d.advance(100);
        must(&d, STOP);
        let r = d.seen().reel.unwrap();
        assert_eq!((r.length, r.left), (reel_length(100), reel_length(100) - 100), "{armed} of {tracks}");
    }
}

/// It's warned of at five minutes, at one and at the end, each once.
#[test]
fn a_reel_running_out_is_warned_of() {
    let log = Arc::new(Log::discard());
    let takes = vec![Take::default()];
    let cfg = Config {
        tracks: 1,
        rate: 100,
        takes,
        reel: Some(400 * 100),
        log: Some(log.clone()),
        ..Config::default()
    };
    let d = deck_with(cfg);
    must(&d, Command::Arm { track: 0, on: true });
    must(&d, REC);
    for _ in 0..450 {
        d.advance(100);
    }
    let warned: Vec<String> = log.since(0).0.into_iter().filter(|l| l.warn).map(|l| l.text).collect();
    assert_eq!(
        warned,
        ["reel 1: 5 min left", "reel 1: 1 min left", "the end of reel 1: stopped at 0:06:40.0"]
    );

    // Started near the end (Warren, 2026-12-27: the last ten seconds of a bare reel): no minutes
    // left to say, only the end. The tape before it is all still there to record on.
    let from = log.since(0).1;
    must(&d, Command::NewReel);
    must(&d, Command::Transport { mode: Mode::Ff });
    while d.mode() != Mode::Stop {
        d.advance(100);
    }
    must(&d, Command::Transport { mode: Mode::Rew });
    while d.seen().position > 393 * 100 {
        d.advance(10);
    }
    must(&d, STOP);
    d.advance(100);
    must(&d, REC);
    for _ in 0..12 {
        d.advance(100);
    }
    let warned: Vec<String> = log.since(from).0.into_iter().filter(|l| l.warn).map(|l| l.text).collect();
    assert_eq!(warned, ["the end of reel 2: stopped at 0:06:40.0"]);
    assert_eq!((left(&d), d.seen().tape_left()), ((2, 0), Some(0)));
    must(&d, Command::Rtz);
    assert_eq!(d.seen().tape_left(), Some(400 * 100));
    must(&d, REC);
}

/// NEW REEL moves a blank take to the new reel, and pressed twice doesn't skip one, but says the
/// reel is blank, as it does in a project nothing is recorded in; it's only while stopped, and not where there are none.
#[test]
fn new_reel() {
    let d = reels(&[(1, 500)]);
    must(&d, Command::NewTake);
    for want in [Ok(()), Err(Refusal::ReelBlank)] {
        assert_eq!(d.command(Command::NewReel).map(|_| ()), want);
        assert_eq!((d.seen().take, d.seen().take_count, left(&d)), (2, 2, (2, 1000)));
    }
    let bare = reels(&[(1, 0)]);
    assert_eq!(
        (bare.command(Command::NewReel).map(|_| ()), left(&bare)),
        (Err(Refusal::ReelBlank), (1, 1000))
    );
    must(&d, Command::Transport { mode: Mode::Play });
    assert_eq!(d.command(Command::NewReel), Err(Refusal::Rolling));
    must(&d, STOP);
    must(&d, Command::LoadTake { take: 1 });
    assert_eq!(left(&d), (1, 500), "a take brings its reel");
    let d = recorded(100);
    assert_eq!((d.seen().reel, d.command(Command::NewReel)), (None, Err(Refusal::NoReel)));
}

/// A take in the trash keeps its tape until the trash is emptied, or it comes back.
#[test]
fn the_trash_is_still_on_the_reel() {
    let d = reels(&[(1, 600), (1, 400)]);
    let gone = d.drop_takes(&[1]).unwrap();
    assert_eq!(left(&d), (1, 0));
    d.add_takes(gone);
    assert_eq!(left(&d), (1, 0));
    d.drop_takes(&[1]).unwrap();
    d.trash_emptied(&[1]);
    assert_eq!(left(&d), (1, 600));
}

/// On REW and FF the tape goes by, shown and not heard: every track not on its input, and how far
/// it went in each block, to where it stops. An armed track goes as in PLAY, by AUTO INPUT, but
/// its input is heard whichever it shows.
#[test]
fn winding_shows_the_tape() {
    let d = recorded(10 * SEC);
    let last = |d: &Deck<TestAudio>| d.with_audio(|a| a.last[..2].to_vec());
    let wound = |d: &Deck<TestAudio>| d.with_audio(|a| std::mem::take(&mut a.wound));
    must(&d, Command::Rtz);
    must(&d, arm(1, true));
    advance(&d, 1);
    assert_eq!((last(&d), wound(&d)), (vec![Source::Silent, Source::Input], vec![]), "stopped");
    let live = d.with_audio(|a| a.live.len());
    let (take, from) = (d.seen().take, d.seen().position);
    must(&d, transport(Mode::Ff));
    advance(&d, 5);
    assert_eq!(last(&d), [Source::Wind, Source::Wind], "AUTO INPUT is on");
    let went = wound(&d);
    assert_eq!((went.len(), went[0].1, went[4].2), (5, from, d.seen().position));
    assert!(went.iter().all(|w| w.0 == take && w.1 <= w.2), "{went:?}");
    assert!(went.windows(2).all(|w| w[0].2 == w[1].1), "nothing's left out: {went:?}");
    must(&d, Command::AutoInput { on: false });
    advance(&d, 1);
    assert_eq!(last(&d), [Source::Wind, Source::Input], "AUTO INPUT off");
    must(&d, transport(Mode::Rew));
    advance(&d, 100);
    assert_eq!((d.seen().mode, d.seen().position), (Mode::Stop, 0));
    let went = wound(&d);
    assert!(went.iter().skip(1).all(|w| w.1 >= w.2), "{went:?}");
    assert_eq!(went.last().unwrap().2, 0, "to the very top");
    assert_eq!(d.with_audio(|a| a.live.len()), live, "track 2's input was heard throughout");
}

/// The backend's told how fast the tape winds at every block, whatever the meters show: under 0 on
/// REW, and 0 stopped or playing.
#[test]
fn winding_says_its_speed() {
    let d = recorded(60 * SEC);
    let speeds = |d: &Deck<TestAudio>| d.with_audio(|a| std::mem::take(&mut a.speeds));
    must(&d, Command::AutoInput { on: false });
    for n in 0..2 {
        must(&d, arm(n, true)); // every track on its input
    }
    must(&d, Command::Rtz);
    speeds(&d);
    advance(&d, 2);
    assert_eq!(speeds(&d), [0.0, 0.0], "stopped");
    must(&d, transport(Mode::Ff));
    advance(&d, 800); // 2 s at 1x, and 5 s gathering
    let s = speeds(&d);
    assert_eq!((s.len(), s[0], s[799]), (800, 1.0, 8.0));
    assert!(s.windows(2).all(|w| w[1] >= w[0] - 1.0), "gathering, to a frame: {s:?}");
    must(&d, transport(Mode::Rew));
    advance(&d, 3);
    assert!(speeds(&d).iter().all(|v| *v < 0.0));
    must(&d, transport(Mode::Play));
    advance(&d, 2);
    assert_eq!(speeds(&d), [0.0, 0.0], "PLAY");
}

/// The state says what each track is played from, by the same choice the audio is given: at every
/// block, except one a pass goes in or out in, the state before it is what the block was given.
#[test]
fn the_state_says_what_a_track_is_played_from() {
    use PlayedFrom::{Input, Silent, Tape};
    let source = |d: &Deck<TestAudio>| {
        let t = d.seen().tracks;
        (t[0].source.unwrap(), t[1].source.unwrap())
    };
    // Track 1 armed, track 2 not: n blocks, each checked, and what's said after them.
    let run = |d: &Deck<TestAudio>, n: usize| {
        for _ in 0..n {
            let before = d.seen();
            d.advance(7);
            let after = d.seen();
            if (before.mode, before.punch.pass) == (after.mode, after.punch.pass) {
                let given = d.with_audio(|a| a.last.clone());
                for (t, s) in before.tracks.iter().zip(given) {
                    assert_eq!(t.source, Some(s.played_from(t.armed)), "{:?} at {}", s, before.position);
                }
            }
        }
        source(d)
    };
    for auto in [true, false] {
        let d = recorded(10 * SEC);
        let plain = if auto { Tape } else { Input }; // an armed track in plain PLAY
        must(&d, Command::AutoInput { on: auto });
        must(&d, arm(0, true));
        must(&d, Command::Rtz);
        assert_eq!(source(&d), (Input, Silent), "stopped, at once");
        assert_eq!(run(&d, 2), (Input, Silent), "stopped");
        must(&d, transport(Mode::Ff));
        assert_eq!(run(&d, 2), (Input, Silent), "winding");
        must(&d, transport(Mode::Rew));
        assert_eq!(run(&d, 1), (Input, Silent), "winding back");
        must(&d, transport(Mode::Stop));
        must(&d, transport(Mode::Play));
        assert_eq!(source(&d), (plain, Tape), "PLAY, before a block of it");
        assert_eq!(run(&d, 2), (plain, Tape), "PLAY");
        must(&d, transport(Mode::Rec));
        assert_eq!(run(&d, 2), (Input, Tape), "REC");
        must(&d, transport(Mode::Play));
        assert_eq!(run(&d, 2), (plain, Tape), "punched out by hand");
        must(&d, transport(Mode::Stop));

        // An auto punch, 300 to 400, and a rehearsal of it: from tape round it, AUTO INPUT or not.
        for m in [300, 400] {
            d.inner.lock().unwrap().pos = m;
            must(&d, Command::Mark);
        }
        d.inner.lock().unwrap().pos = 300;
        must(&d, Command::PunchPre);
        for rehearse in [false, true] {
            must(&d, Command::Rehearse { on: rehearse });
            let pass = || {
                must(&d, Command::Punch);
                assert_eq!(run(&d, 10), (Tape, Tape), "pre-roll");
                assert_eq!((run(&d, 38), d.seen().punch.pass), ((Input, Tape), Pass::In));
                assert_eq!((run(&d, 14), d.seen().punch.pass), ((Tape, Tape), Pass::None), "after it");
                assert_eq!(d.seen().mode, Mode::Play);
            };
            // Its pass ended while it rolls on: plain PLAY's rule again, with nothing else in the
            // state to say so.
            for c in [
                Command::Rtz,
                Command::Nudge { by_ms: -100 },
                Command::Go { to: Target::Here, then: Then::Play, mark: None },
            ] {
                pass();
                must(&d, c);
                assert_eq!((d.seen().mode, d.seen().punch.pass), (Mode::Play, Pass::None));
                assert_eq!(source(&d), (plain, Tape), "at once");
                assert_eq!(run(&d, 3), (plain, Tape), "played on");
                must(&d, transport(Mode::Stop));
            }
            // PLAY stops it, and PLAY again plays.
            pass();
            must(&d, transport(Mode::Play));
            assert_eq!((d.seen().mode, run(&d, 1)), (Mode::Stop, (Input, Silent)));
            must(&d, transport(Mode::Play));
            assert_eq!(run(&d, 3), (plain, Tape), "PLAY again");
            must(&d, transport(Mode::Stop));
        }

        // A mute changes nothing of it, and arming does at once.
        must(&d, Command::MuteAll { on: true });
        assert_eq!(run(&d, 1), (Input, Silent), "muted");
        must(&d, transport(Mode::Play));
        assert_eq!(run(&d, 1), (plain, Tape), "muted, in PLAY");
        must(&d, transport(Mode::Rec));
        must(&d, arm(1, true));
        assert_eq!(source(&d), (Input, Input), "armed in REC");
    }
}

/// The control room's ports before a backend says its mixes: Dexter's, unless it's told whose.
#[test]
fn the_mixes_ports_are_the_clients() {
    let ports = |cfg: Config| Deck::new(cfg, TestAudio::new(1)).mixes().unwrap()[0].ports.clone();
    assert_eq!(ports(Config::default()), ["dexter:monitor_L", "dexter:monitor_R"]);
    let capstan = Config { client: "capstan".into(), ..Config::default() };
    assert_eq!(ports(capstan), ["capstan:monitor_L", "capstan:monitor_R"]);
}
