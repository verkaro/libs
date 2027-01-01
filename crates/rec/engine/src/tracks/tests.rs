use super::*;
use crate::rt::{BlockHeader, RtRings};
use crate::{Sizes, rings};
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

/// A recorder that reads the round trip in a marker, as vkro's does: the input after the tracks holds it,
/// sample by sample, for the track's place and the word for it.
#[derive(Default)]
struct Marker {
    /// The round trip now, and what it was before it last moved.
    now: (i64, Option<i64>),
    /// What the block says of its later parts.
    ahead: Vec<(usize, i64)>,
    lost: usize,
}

impl Marker {
    fn said(&self) -> Placed {
        let (back, was) = self.now;
        let word = match was {
            Some(was) => format!("marker {back} moved {:+}", back - was),
            None => format!("marker {back}"),
        };
        Placed { back, word: word.into() }
    }
}

impl Placing for Marker {
    fn place(&mut self, _: usize) -> Placed {
        self.said()
    }
    fn still(&mut self, _: usize, _: &Placed) -> Placed {
        self.said()
    }
    fn arrived(&mut self, b: &Arrived, cuts: &mut Vec<usize>) {
        self.lost += b.lost;
        let mut trip = self.now.0;
        for (i, s) in b.extra(0).iter().enumerate() {
            if *s as i64 != trip {
                trip = *s as i64;
                self.ahead.push((i, trip));
                cuts.push(i);
            }
        }
    }
    fn part(&mut self, from: usize) {
        if self.ahead.first().is_some_and(|a| a.0 == from) {
            let trip = self.ahead.remove(0).1;
            self.now = (trip, (self.now.0 != 0).then_some(self.now.0));
        }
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
    /// The round trip the marker says, from a frame on, and the frame it changes at.
    trip: i64,
    slips: Vec<(i64, i64)>,
}

impl<P: Placing + 'static> Rig<P> {
    fn new(name: &str, placing: P) -> Rig<P> {
        let dir = TempDir::new(name);
        let yaml = "jack: {driver: dummy, rate: 48000, period: 64}\ntracks: [{name: A, input: 1}, {name: B, input: 2}]\n";
        fs::write(dir.0.join("dexter.yaml"), yaml).unwrap();
        let p = Project::open(&dir.0, &["system:capture_1".into(), "system:capture_2".into()]).unwrap();
        let log = Arc::new(Log::discard());
        let tape = Tape::open(&p, log.clone()).unwrap();
        let (rt, capture, _) = rings(Sizes { tracks: N, extra: 1, rate: RATE, shortest: 32, seconds: 2.0 });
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
        Rig {
            dir,
            deck,
            tape,
            feed,
            rt,
            seek: 0,
            on: false,
            cueing: false,
            q: 0,
            t: 0,
            trip: 700,
            slips: Vec::new(),
        }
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
        for k in 0..n {
            if let Some(i) = self.slips.iter().position(|s| s.0 == self.t + k as i64) {
                self.trip = self.slips.remove(i).1;
            }
            self.rt.cap_samples.push(self.trip as f32).unwrap();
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

/// The place slips in the lead-in, in the punch and in its tail, 6 frames either way, at every frame of a
/// block: what's read back, from a project opened afresh, is each frame where it belongs, the later one
/// where two do, silence where none does. And the lead-in and the tail stay outside the punch.
#[test]
fn a_slip_is_placed_at_its_frame() {
    for k in 0..64 {
        for by in [6, -6] {
            slip_session(k, by);
        }
    }
}

fn slip_session(k: i64, by: i64) {
    let mut r = Rig::new(&format!("slip-{k}-{by}"), Marker::default());
    r.mode(Mode::Rec);
    r.run(16_000);
    let under = r.heard();
    r.stop();
    r.deck.command(Command::Rtz).unwrap();
    r.mode(Mode::Play);
    r.run(4800);
    // In the input kept for the lead-in; in the punch; and in the tail after it.
    let t = r.t;
    let slips = [t + 640 + k, t + 1280 + 2560 + k, t + 1280 + 6400 + 320 + k];
    r.slips = vec![(slips[0], 700 + by), (slips[1], 700), (slips[2], 700 + by)];
    r.run(1280);
    let from = r.q;
    r.mode(Mode::Rec);
    r.run(6400);
    let until = r.q;
    r.mode(Mode::Play);
    let heard = r.heard();
    r.run(3200);
    assert!(r.slips.is_empty());
    r.stop();

    // Where each frame captured in the punch belongs, the later over the earlier.
    let (a, b) = (from - 2400, until + 2400);
    let mut want = vec![0.0; (b - a) as usize];
    for t in from - heard - 2000..until - heard + 2000 {
        let back = if (slips[0]..slips[1]).contains(&t) || t >= slips[2] { 700 + by } else { 700 };
        if let Some(w) = want.get_mut((t + heard - back - a) as usize) {
            *w = sample(t, 0);
        }
    }
    let got = r.read(0, a, want.len());
    for (i, s) in got.iter().enumerate() {
        let p = a + i as i64;
        if (from + 300..until - 300).contains(&p) {
            assert_eq!(*s, want[i], "{by} at {k}: the punch, {} after its in-point", p - from);
        } else if p < from - 300 || p >= until + 300 {
            assert_eq!(*s, sample(p + 700 - under, 0), "{by} at {k}: outside it, at {p}");
        }
    }
    let index = r.index();
    let words: Vec<&str> = index.lines().filter_map(|l| l.split_once("placed ").map(|w| w.1)).collect();
    let (up, down) = (format!("marker {} moved {by:+}", 700 + by), format!("marker 700 moved {:+}", -by));
    assert_eq!(words, ["marker 700", "marker 700", &up, &down, &up], "{index}");
    assert!(r.tape.write_error().is_empty());
}

/// A block lost whole in the callback, and a slip in the one after it: the lost frames are silence under
/// the old place, and the recorder is told how many there were.
#[test]
fn a_slip_after_lost_frames() {
    let mut r = Rig::new("slip-lost", Marker::default());
    r.mode(Mode::Rec);
    r.run(6400);
    let gap = r.q;
    r.slips = vec![(r.t + 100 + 10, 706)];
    r.block(64, 100);
    r.run(6400);
    let (end, heard) = (r.q, r.heard());
    r.stop();
    assert_eq!(r.deck.with_audio(|b| b.0.placing.lost), 100);
    let got = r.read(0, 0, end as usize);
    let at = |p: i64| got[p as usize];
    for p in gap - 700..gap - 600 {
        // The new file begins 6 frames back, over the last of what's under it.
        assert_eq!(at(p), 0.0, "lost, at {p}");
    }
    for p in gap - 600 + 10 - 6..end - FADE as i64 {
        assert_eq!(at(p), sample(p + 706 - heard, 0), "at {p}");
    }
}

/// The server goes in a punch and comes back with rings of its own, and a period far from the first: the
/// punch is closed with what it had, and the same deck plays and records on them.
#[test]
fn the_server_comes_back_under_the_same_deck() {
    let mut r = Rig::new("rejoin", Marker::default());
    r.mode(Mode::Rec);
    r.run(9600);
    let end = r.q;
    r.mode(Mode::Stop);
    let (rt, capture, _) = rings(Sizes { tracks: N, extra: 1, rate: RATE, shortest: 32, seconds: 2.0 });
    r.deck.with_audio(|b| b.0.rejoin(capture));
    assert!(!r.deck.with_audio(|b| b.0.pending()));
    let (seek, .., on) = r.feed.latest();
    assert!(!on && seek != r.seek, "a seek the new callback hasn't had");
    r.rt = rt;
    r.run(640);
    r.deck.command(Command::NewTake).unwrap();
    r.mode(Mode::Rec);
    for _ in 0..40 {
        r.block(512, 0);
    }
    let (last, heard) = (r.q, r.heard());
    r.stop();
    r.tape.close().unwrap();
    let read = |take, track, pos, n: usize| {
        let mut buf = vec![0.0; n];
        rec_project::read_take(&r.dir.0, take).unwrap().read(track, pos, &mut buf).unwrap();
        buf
    };
    assert!(read(1, 0, FADE as i64, (end - 4000) as usize).iter().all(|s| *s != 0.0), "what it had");
    for (i, s) in read(2, 0, FADE as i64, last as usize - 2 * FADE).iter().enumerate() {
        assert_eq!(*s, sample(i as i64 + FADE as i64 + 700 - heard, 0), "at {i}");
    }
}

/// The rings hold the seconds asked for at the shortest period, whatever it starts at.
#[test]
fn the_rings_hold_their_seconds_at_the_shortest_period() {
    let (mut rt, ..) = rings(Sizes { tracks: 1, extra: 1, rate: RATE, shortest: 32, seconds: 1.0 });
    let blocks = RATE as usize / 32;
    assert!(rt.cap_headers.slots() >= blocks);
    assert!(rt.cap_samples.write_chunk_uninit(blocks * 32 * 2).is_ok());
}

/// A jump pressed just as frames are lost is kept: the block after the silence isn't placed by the old clock.
#[test]
fn a_jump_as_frames_are_lost_is_kept() {
    let mut r = Rig::new("jump-lost", Once::default());
    r.mode(Mode::Rec);
    r.run(480_000);
    r.stop();
    r.deck.command(Command::Rtz).unwrap();
    r.mode(Mode::Play);
    r.run(9600);
    let before = r.q;
    r.deck.command(Command::Nudge { by_ms: 4000 }).unwrap();
    r.block(64, 100);
    r.run(640);
    assert!(r.q >= before + 192_000, "from {before} to {}", r.q);
}
