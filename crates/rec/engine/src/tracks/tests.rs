use super::*;
use crate::rings;
use crate::rt::{BlockHeader, RtRings};
use rec_deck::Config;
use rec_project::Project;
use rec_protocol::{Command, Engine as _, Health, Mode};
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

const N: usize = 2;
const RATE: u32 = 48_000;
/// More than the fade a recording plays in and out with.
const FADE: usize = 2400;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let d = std::env::temp_dir().join(format!("rec-engine-{}-{name}", std::process::id()));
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

/// How far back each track is now, and what was asked.
#[derive(Default)]
struct Figures {
    back: [i64; N],
    asked: usize,
    opened: Vec<(u32, usize, i64, i64)>,
}

/// A recorder that asks once a punch, as Dexter does.
#[derive(Clone, Default)]
struct Once(Arc<Mutex<Figures>>);

impl Placing for Once {
    fn place(&mut self, track: usize) -> Placed {
        let mut f = self.0.lock().unwrap();
        f.asked += 1;
        Placed { back: f.back[track], word: "jack 0".into() }
    }
    fn opened(&mut self, take: u32, track: usize, from: i64, back: i64) {
        self.0.lock().unwrap().opened.push((take, track, from, back));
    }
}

struct Backend<P>(Tracks<P>);

impl<P: Placing> Audio for Backend<P> {
    fn process(&mut self, take: u32, pos: i64, frames: usize, src: &[Source], peaks: &mut [f64]) {
        self.0.process(take, pos, frames, src, peaks);
    }
    fn disk_free(&self) -> i64 {
        1 << 40
    }
    fn bytes_per_track_second(&self) -> i64 {
        RATE as i64 * 3
    }
    fn health(&self) -> Health {
        Health::default()
    }
    fn record_span(&mut self, from: i64, until: i64) {
        self.0.record_span(from, until);
    }
}

/// The sample track c captures at frame t since the start: which, and when, in 24 bits.
fn sample(t: i64, c: usize) -> f32 {
    (t * N as i64 + c as i64 + 1) as f32 / 8_388_608.0
}

/// A deck over a project, and a callback stood in for: it cues for a period, rolls, and captures.
struct Rig<P: Placing + 'static> {
    dir: TempDir,
    deck: Deck<Backend<P>>,
    tape: Arc<Tape>,
    feed: Arc<Requests>,
    rt: RtRings,
    seek: u32,
    on: bool,
    cueing: bool,
    /// Where the tape is, and how many frames there have been since the start.
    q: i64,
    t: i64,
}

impl<P: Placing + 'static> Rig<P> {
    fn new(name: &str, placing: P) -> Rig<P> {
        let dir = TempDir::new(name);
        let yaml = "jack: {driver: dummy, rate: 48000, period: 64}\ntracks: [{name: A, input: 1}, {name: B, input: 2}]\n";
        fs::write(dir.0.join("dexter.yaml"), yaml).unwrap();
        let p = Project::open(&dir.0, &["system:capture_1".into(), "system:capture_2".into()]).unwrap();
        let log = Arc::new(Log::discard());
        let tape = Tape::open(&p, log.clone()).unwrap();
        let (rt, capture, _) = rings(N, RATE, 32, 2.0);
        let feed = Arc::new(Requests::default());
        let setup = Setup {
            tracks: N,
            rate: RATE,
            ctrl: Arc::new(Control::default()),
            capture,
            feed: feed.clone(),
            tape: tape.clone(),
            log,
        };
        let deck = Deck::new(
            Config { tracks: N, rate: RATE, ..Config::default() },
            Backend(Tracks::new(setup, placing)),
        );
        deck.command(Command::Arm { track: 0, on: true }).unwrap();
        Rig { dir, deck, tape, feed, rt, seek: 0, on: false, cueing: false, q: 0, t: 0 }
    }

    /// One period, with so many frames lost before it, drained at once.
    fn block(&mut self, n: usize, lost: usize) {
        let (seek, _, pos, on) = self.feed.latest();
        let cues = seek != self.seek;
        if cues {
            (self.seek, self.on, self.q) = (seek, on, pos);
        }
        self.cueing = cues;
        let rolling = self.on && !self.cueing;
        self.t += lost as i64;
        if rolling {
            self.q += lost as i64;
        }
        for c in 0..N {
            for k in 0..n {
                self.rt.cap_samples.push(sample(self.t + k as i64, c)).unwrap();
            }
        }
        let h = BlockHeader {
            frames: n as u32,
            dropped: lost as u32,
            frame_time: self.t as u32,
            q: self.q,
            seek: self.seek,
            rolling,
            play_peak: [0.0; MAX_IN],
        };
        self.rt.cap_headers.push(h).unwrap();
        self.t += n as i64;
        if rolling {
            self.q += n as i64;
        }
        drain(&self.deck, |b| &mut b.0);
    }

    /// Runs for about so many frames, in periods of 64.
    fn run(&mut self, frames: usize) {
        for _ in 0..frames / 64 {
            self.block(64, 0);
        }
    }

    fn mode(&self, mode: Mode) {
        self.deck.command(Command::Transport { mode }).unwrap();
    }

    /// Stops, and waits for the tails.
    fn stop(&mut self) {
        self.mode(Mode::Stop);
        self.run(8000);
        assert!(!self.deck.with_audio(|b| b.0.pending()));
    }

    /// The tape's place less the clock's: a sample captured at t was heard against t + this.
    fn heard(&self) -> i64 {
        self.q - self.t
    }

    /// Take 1's track as it plays back, from a project opened afresh.
    fn read(&mut self, track: usize, pos: i64, frames: usize) -> Vec<f32> {
        self.tape.close().unwrap();
        let mut take = rec_project::read_take(&self.dir.0, 1).unwrap();
        let mut buf = vec![0.0; frames];
        take.read(track, pos, &mut buf).unwrap();
        buf
    }

    fn index(&self) -> String {
        fs::read_to_string(self.dir.0.join("take01/segments.txt")).unwrap()
    }
}

/// What's played at REC is recorded where the performer heard it, for as long as the round trip after
/// STOP as before it, and not a frame is asked for beyond the punch's opening and the history's.
#[test]
fn a_recording_lands_a_round_trip_back() {
    let once = Once::default();
    once.0.lock().unwrap().back = [700, 0];
    let mut r = Rig::new("lands", once.clone());
    r.mode(Mode::Rec);
    r.run(6400);
    let (end, heard) = (r.q, r.heard());
    assert!(end > 6000);
    once.0.lock().unwrap().back = [900, 0]; // it moves in the recording, and isn't asked for
    r.stop();
    let got = r.read(0, 0, end as usize);
    for (p, s) in got.iter().enumerate().take(end as usize - FADE).skip(FADE) {
        assert_eq!(*s, sample(p as i64 + 700 - heard, 0), "at {p}");
    }
    assert!(r.read(0, end, 64).iter().any(|s| *s != 0.0), "then a fade");
    assert_eq!(r.read(0, end + 2400, 64), [0.0; 64], "then nothing");
    assert_eq!(once.0.lock().unwrap().opened, [(1, 0, 0, 700)]);
    assert_eq!(r.index().lines().filter(|l| l.contains("started")).count(), 1, "{}", r.index());
}

/// A punch into a rolling tape has a lead-in from the input kept before it, and its out-point and a
/// handle after: so the file is longer than the punch at both ends, by 50 ms.
#[test]
fn a_punch_has_a_handle_either_side() {
    let once = Once::default();
    once.0.lock().unwrap().back = [500, 500];
    let mut r = Rig::new("handles", once.clone());
    r.mode(Mode::Rec);
    r.run(48_000);
    r.stop();
    r.deck.command(Command::Rtz).unwrap();
    r.mode(Mode::Play);
    r.run(9600);
    let from = r.q;
    r.mode(Mode::Rec);
    r.run(9600);
    let until = r.q;
    r.mode(Mode::Play);
    r.run(9600);
    let heard = r.heard();
    r.stop();
    let index = r.index();
    let punch = index.lines().find(|l| l.contains(".2.wav")).unwrap().to_string();
    let at = from - 2400;
    assert!(punch.contains(&format!("at {at} ")), "{punch}");
    assert!(punch.contains(&format!("from {from}")), "{punch}");
    assert!(index.contains(&format!("{until}")), "{index}");
    let got = r.read(0, from, (until - from) as usize);
    for (k, s) in got.iter().enumerate().skip(FADE).take((until - from) as usize - 2 * FADE) {
        assert_eq!(*s, sample(from + k as i64 + 500 - heard, 0), "at {k}");
    }
}

/// Frames the disk fell behind on are silence, where they belong, and what follows is in its place.
#[test]
fn lost_frames_are_silence_in_their_place() {
    let mut r = Rig::new("lost", Once::default());
    r.mode(Mode::Rec);
    r.run(3200);
    let gap = r.q;
    r.block(64, 300);
    r.run(3200);
    let (end, heard) = (r.q, r.heard());
    r.stop();
    for (p, s) in r.read(0, 0, end as usize).iter().enumerate().take(end as usize - FADE).skip(FADE) {
        let p = p as i64;
        let want = if (gap..gap + 300).contains(&p) { 0.0 } else { sample(p - heard, 0) };
        assert_eq!(*s, want, "at {p}");
    }
}

/// Giving up on the tails closes what's there, each with its out-point.
#[test]
fn given_up_a_punch_is_closed_with_what_it_has() {
    let once = Once::default();
    once.0.lock().unwrap().back = [5000, 0];
    let mut r = Rig::new("given-up", once);
    r.mode(Mode::Rec);
    r.run(9600);
    r.mode(Mode::Stop);
    r.run(128);
    assert!(r.deck.with_audio(|b| b.0.pending()), "a tail is still coming");
    r.deck.with_audio(|b| b.0.give_up());
    assert!(!r.deck.with_audio(|b| b.0.pending()));
    let take = {
        r.tape.close().unwrap();
        rec_project::read_take(&r.dir.0, 1).unwrap()
    };
    assert!(take.problems.is_empty(), "{:?}", take.problems);
    assert!((4000..5000).contains(&take.length()), "{}", take.length());
}
