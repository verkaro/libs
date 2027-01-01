//! The tracks, off the audio thread: what the callback captured is handed to the deck block by
//! block ([`drain`]), recorded through each punch's window into the tape, and playback kept in
//! step with the deck. It's the part of a backend ([`rec_deck::Audio`]) that two recorders share; each
//! has its own around it.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rec_deck::{Audio, Deck, SILENCE_DB, Source};
use rec_log::Log;
use rec_tape::{PassingThread, Tape};

use crate::feeder::Requests;
use crate::rings::Capture;
use crate::rt::{BlockHeader, Control, MAX_IN};

/// How far back a track's input goes, and how that's known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// The round trip in frames, from the outputs the performers hear to this input.
    pub back: i64,
    /// The word for it in `segments.txt`: `loopback +6`, `jack 46`, `marker 694`
    /// ([`rec_project::Segment::placed`]).
    pub word: Arc<str>,
}

/// A block as it comes out of the capture ring, for a recorder that reads where its recordings go in it.
pub struct Arrived<'a> {
    pub frames: usize,
    /// Frames lost just before it. They've gone to the deck already, as silence.
    pub lost: usize,
    /// The server's frame time at its start.
    pub time: u32,
    /// Its samples, input by input, and how many of the inputs are tracks.
    samples: &'a [f32],
    tracks: usize,
}

impl Arrived<'_> {
    /// The samples of an input that isn't a track, from 0 ([`crate::Sizes::extra`]).
    pub fn extra(&self, i: usize) -> &[f32] {
        &self.samples[(self.tracks + i) * self.frames..][..self.frames]
    }
}

/// The recorder's say in where its recordings go.
pub trait Placing: Send {
    /// A punch opens on track, or the kept input that leads into one begins: how far back does
    /// its input go?
    fn place(&mut self, track: usize) -> Placed;

    /// At every block after that: is it still so? One that asks no more, as Dexter, says as it was,
    /// so a recording is placed by what was known as its punch opened.
    fn still(&mut self, _track: usize, was: &Placed) -> Placed {
        was.clone()
    }

    /// A block has come, and the deck is about to have it. If any track's place moves within it, the
    /// frames where it does go in `cuts`, in order: the deck then has the block in parts, cut there, so
    /// each part is placed by what was so for all of it.
    fn arrived(&mut self, _block: &Arrived, _cuts: &mut Vec<usize>) {}

    /// The part of that block from this frame on is next (from 0, then from each cut): what
    /// [`Placing::place`] and [`Placing::still`] say is for it.
    fn part(&mut self, _from: usize) {}

    /// A punch has opened: track records take from there, placed so many frames back.
    fn opened(&mut self, _take: u32, _track: usize, _from: i64, _back: i64) {}
}

/// A stretch of take positions a track records: from its punch-in to its punch-out. The input
/// in a block the callback clocked at q is placed at q − r, the round trip from the outputs
/// back to this input, so a performer's playing lands where they heard it. After the punch-out
/// the input keeps coming for r frames that belong before it: the tail. It's placed by counting
/// on from the window's last clocked block, since captured blocks come without gaps.
///
/// A window records a handle either side of its punch (`docs/fades.md`): it starts up to a
/// handle before the punch-in (`from`), and goes on a handle after the punch-out (`until`).
struct Window {
    take: u32,
    /// The seek whose clock places it.
    seek: u32,
    /// Where it starts recording: the punch-in less the handle it could have.
    in_: i64,
    /// Open (i64::MAX) until the punch-out; then the punch-out plus a handle.
    out: i64,
    /// The punch-in, and the punch-out once there is one.
    from: i64,
    until: Option<i64>,
    /// How its input is placed.
    placed: Placed,
    /// The clock position of the next block, once started.
    next: i64,
    started: bool,
    /// Its file has begun (Tape::begin).
    begun: bool,
}

const OPEN: i64 = i64::MAX;

/// Each track's latest input, a handle's worth, for the next punch-in's lead-in.
#[derive(Default)]
struct History {
    samples: VecDeque<f32>,
    /// The clock position it goes up to. None: there's none yet.
    end: Option<i64>,
    /// How it's placed, oldest first: a stretch for each place it has had.
    runs: VecDeque<Run>,
}

/// A stretch of the history, in one place.
struct Run {
    /// The take position of its first frame, and how many there are.
    at: i64,
    frames: usize,
    placed: Placed,
}

impl History {
    fn clear(&mut self) {
        self.end = None;
        self.samples.clear();
        self.runs.clear();
    }

    /// Takes input in, in the place it has, and lets go of what's older than `keep` frames.
    fn push(&mut self, input: &[f32], at: i64, placed: Placed, keep: usize) {
        match self.runs.back_mut() {
            Some(run) if run.placed == placed => run.frames += input.len(),
            _ => self.runs.push_back(Run { at, frames: input.len(), placed }),
        }
        self.samples.extend(input);
        let mut extra = self.samples.len().saturating_sub(keep);
        self.samples.drain(..extra);
        while let Some(run) = self.runs.front_mut().filter(|_| extra > 0) {
            let gone = extra.min(run.frames);
            (run.at, run.frames, extra) = (run.at + gone as i64, run.frames - gone, extra - gone);
            if run.frames == 0 {
                self.runs.pop_front();
            }
        }
    }
}

/// What [`Tracks::new`] is given.
pub struct Setup {
    /// How many tracks.
    pub tracks: usize,
    pub rate: u32,
    pub ctrl: Arc<Control>,
    pub capture: Capture,
    pub feed: Arc<Requests>,
    pub tape: Arc<Tape>,
    pub log: Arc<Log>,
}

/// The tracks over the blocks drained from the capture ring. A backend holds one, and hands it
/// what the deck asks of it: [`Tracks::process`], `record_span`, `wound` and `winding`.
pub struct Tracks<P> {
    /// The recorder's own.
    pub placing: P,
    ctrl: Arc<Control>,
    tape: Arc<Tape>,
    log: Arc<Log>,
    feed: Arc<Requests>,
    capture: Capture,
    buf: Vec<f32>,
    zeros: Vec<f32>,

    // The block being processed.
    /// Its samples are silence (frames lost).
    silent: bool,
    /// It's the part of what's in `buf` from here on, of `full` frames an input.
    at: usize,
    full: usize,
    played: [f32; MAX_IN],
    /// The callback rolled in it, for the current seek.
    clocked: bool,
    q: i64,
    seek: u32,

    /// The feeder has been asked to play.
    playing: bool,
    play_take: u32,
    /// The latest seek asked for.
    req_seek: u32,
    /// The deck position the next block has unless the deck jumps.
    expect: i64,

    /// Per track: where to record.
    wins: Vec<Vec<Window>>,
    /// Frames of handle either side of a punch: 50 ms.
    handle: i64,
    hist: Vec<History>,
    /// An auto punch-in's in- or out-point in the next block: the part of it to record.
    span: Option<(i64, i64)>,
    /// The levels of the tape going by while the deck winds.
    passing: PassingThread,
    passed: Vec<f64>,
}

impl<P: Placing> Tracks<P> {
    pub fn new(s: Setup, placing: P) -> Tracks<P> {
        let n = s.tracks;
        Tracks {
            placing,
            passing: PassingThread::start(&s.tape, s.log.clone()),
            ctrl: s.ctrl,
            tape: s.tape,
            log: s.log,
            feed: s.feed,
            capture: s.capture,
            buf: Vec::new(),
            zeros: vec![0.0; 16384],
            silent: false,
            at: 0,
            full: 0,
            played: [0.0; MAX_IN],
            clocked: false,
            q: 0,
            seek: 0,
            playing: false,
            play_take: 0,
            req_seek: 0,
            expect: 0,
            wins: (0..n).map(|_| Vec::new()).collect(),
            handle: s.rate as i64 * 50 / 1000,
            hist: (0..n).map(|_| History::default()).collect(),
            span: None,
            passed: vec![SILENCE_DB; n],
        }
    }

    /// One block, as the deck has it ([`rec_deck::Audio::process`]).
    pub fn process(&mut self, take: u32, pos: i64, frames: usize, src: &[Source], peaks: &mut [f64]) {
        self.play(take, pos, frames, src);
        let span = self.span.take().unwrap_or((pos, pos + frames as i64));
        if src.contains(&Source::Wind) {
            self.passing.take_peaks(&mut self.passed);
        } else {
            self.passing.rest();
        }
        for (i, &s) in src.iter().enumerate() {
            self.record(take, i, pos, span, s == Source::Record, frames);
            let input = self.input(i, frames);
            peaks[i] = match s {
                Source::Input | Source::Record => peak_db(input),
                Source::Tape if !self.silent => amp_db(self.played[i]),
                Source::Wind => self.passed[i],
                _ => SILENCE_DB,
            };
        }
    }

    /// The part of the next block to record ([`rec_deck::Audio::record_span`]).
    pub fn record_span(&mut self, from: i64, until: i64) {
        self.span = Some((from, until));
    }

    /// The tape went by in a wind ([`rec_deck::Audio::wound`]).
    pub fn wound(&mut self, take: u32, from: i64, to: i64) {
        self.passing.wound(take, from, to);
    }

    /// How fast it winds ([`rec_deck::Audio::winding`]).
    pub fn winding(&mut self, speed: f64) {
        self.ctrl.wind(speed as f32);
    }

    /// How full the capture ring is, 0–1.
    pub fn fill(&self) -> f32 {
        self.capture.fill()
    }

    /// Track i's samples in the block being processed.
    fn input(&self, i: usize, frames: usize) -> &[f32] {
        let at = i * self.full + self.at;
        if self.silent {
            &self.zeros[..frames]
        } else {
            self.buf.get(at..at + frames).unwrap_or(&self.zeros[..frames])
        }
    }

    /// Keeps playback in step with the deck: the tracks on Tape are heard, and a start or a jump
    /// of the deck's position (a locate, a new take) is a seek, which the callback cues and then
    /// keeps the time of.
    fn play(&mut self, take: u32, pos: i64, frames: usize, src: &[Source]) {
        let mut mask = 0u64;
        let mut rolling = false;
        for (i, &s) in src.iter().enumerate() {
            if s == Source::Tape {
                mask |= 1 << i;
            }
            rolling |= matches!(s, Source::Tape | Source::Record);
        }
        self.ctrl.play_mask.store(mask, Ordering::Relaxed);
        if rolling && (!self.playing || take != self.play_take || pos != self.expect) {
            self.req_seek = self.req_seek.wrapping_add(1);
            self.feed.request(self.req_seek, take, pos, true);
            (self.playing, self.play_take, self.clocked) = (true, take, false);
        } else if !rolling && self.playing {
            self.req_seek = self.req_seek.wrapping_add(1);
            self.feed.request(self.req_seek, 0, 0, false);
            self.playing = false;
        }
        self.expect = if self.clocked { pos + frames as i64 } else { pos };
    }

    /// Opens and closes track's windows as the deck punches it in and out, and writes the
    /// block's input into them. span is the part of the block to record, in take positions:
    /// the whole block, unless an auto punch-in starts or ends in it, at its frame.
    fn record(&mut self, take: u32, track: usize, pos: i64, span: (i64, i64), rec: bool, frames: usize) {
        let last_open = self.wins[track].last().is_some_and(|w| w.out == OPEN);
        let (from, until) = span;
        let n = frames as i64;
        if rec && !last_open {
            self.open_window(take, track, from);
        } else if !rec && last_open {
            // The punch-out: where the recording got to. (The deck may already have moved on,
            // as when RTZ follows STOP before this block.)
            let w = self.wins[track].last_mut().unwrap();
            let end = if w.started { w.next } else { pos };
            (w.until, w.out) = (Some(end), end + self.handle);
        }
        if rec && until < pos + n {
            // An auto punch-out, at its frame.
            let w = self.wins[track].last_mut().unwrap();
            (w.until, w.out) = (Some(until), until + self.handle);
        }

        let mut wins = std::mem::take(&mut self.wins[track]);
        wins.retain_mut(|w| {
            // The clock position of this block.
            let clocked = self.clocked && self.seek == w.seek;
            if !clocked && !w.started {
                return true; // cueing: nothing to place yet
            }
            w.placed = self.placing.still(track, &w.placed);
            let at = if clocked {
                w.started = true;
                self.q
            } else if w.out != OPEN {
                w.next // the tail: count on
            } else {
                // Still punched in, but the clock has gone (the server stopped rolling under
                // us). Close here.
                w.out = w.next - w.placed.back;
                w.next
            };
            w.next = at + n;
            let p0 = at - w.placed.back;
            let (lo, hi) = (p0.max(w.in_), (p0 + n).min(w.out));
            if lo < hi {
                if !w.begun {
                    self.tape.begin(w.take, track, w.from);
                    w.begun = true;
                }
                let input = &self.input(track, frames)[(lo - p0) as usize..(hi - p0) as usize];
                self.tape.write_placed(w.take, track, lo, input, &w.placed.word);
            }
            if w.out != OPEN && p0 + n >= w.out {
                self.finish(w, track); // everything up to the punch-out, and its handle, is in
                return false;
            }
            true
        });
        self.wins[track] = wins;
        self.keep_history(track, frames);
    }

    /// Opens a window for a punch-in at from. It starts a handle before it: from the input kept
    /// in the history, and from this block, which is placed a round trip back
    /// (`docs/fades.md`). A window still recording its handle after a punch-out gives way.
    fn open_window(&mut self, take: u32, track: usize, from: i64) {
        let placed = self.placing.place(track);
        let r = placed.back;
        let mut in_ = (from - self.handle).max(0); // a take starts at zero
        if let Some(prev) = self.wins[track].last_mut() {
            prev.out = prev.out.min(prev.until.unwrap_or(prev.out).max(in_));
            in_ = in_.max(prev.out);
        }
        let mut w = Window {
            take,
            seek: self.req_seek,
            from,
            in_,
            out: OPEN,
            until: None,
            placed,
            next: 0,
            started: false,
            begun: false,
        };
        // What's kept carries straight on into this block, and so does its place.
        let kept = self.hist[track].runs.back().filter(|_| self.hist[track].end == Some(self.q));
        let kept = kept.map(|run| self.placing.still(track, &run.placed));
        if let Some(now) = kept.filter(|now| self.clocked && now.back == r) {
            let p0 = self.q - r;
            if in_ < p0 {
                // The lead-in from before this block. A window whose handle is done gives way
                // first, so the files follow one another.
                if let Some(prev) = self.wins[track].pop_if(|p| p.out <= p0) {
                    self.finish(&prev, track);
                }
                let h = &self.hist[track];
                let mut i = 0;
                for run in &h.runs {
                    let start = in_.max(run.at);
                    let lead: Vec<f32> = (h.samples.range(i..i + run.frames).copied())
                        .skip((start - run.at) as usize)
                        .collect();
                    i += run.frames;
                    if lead.is_empty() {
                        continue;
                    }
                    if !w.begun {
                        self.tape.begin(take, track, from);
                        w.begun = true;
                    }
                    self.tape.write_placed(take, track, start, &lead, &run.placed.word);
                }
                if w.begun {
                    w.placed = now; // in the words it was kept under, so it's one file
                }
            }
        }
        self.wins[track].push(w);
        self.placing.opened(take, track, from, r);
    }

    /// Closes a window's file: its out-point, if it had one, then the end of the file.
    fn finish(&self, w: &Window, track: usize) {
        if !w.begun {
            return; // nothing was written
        }
        if let Some(u) = w.until {
            self.tape.punch_out(w.take, track, u);
        }
        self.tape.end(w.take, track);
    }

    /// Keeps the last handle's worth of track's input, placed by its round trip, for the next
    /// punch-in's lead-in. It starts again whenever the clock doesn't carry straight on; where the
    /// place moves, the rest of it is kept in its new one.
    fn keep_history(&mut self, track: usize, frames: usize) {
        if !self.clocked {
            self.hist[track].clear();
            return;
        }
        let mut h = std::mem::take(&mut self.hist[track]);
        if h.end != Some(self.q) {
            h.clear();
        }
        let placed = match h.runs.back() {
            Some(run) => self.placing.still(track, &run.placed),
            None => self.placing.place(track),
        };
        h.push(self.input(track, frames), self.q - placed.back, placed, self.handle as usize);
        h.end = Some(self.q + frames as i64);
        self.hist[track] = h;
    }

    /// Whether any track still has a window to fill.
    pub fn pending(&self) -> bool {
        self.wins.iter().any(|w| !w.is_empty())
    }

    /// Gives up the windows still waiting for their tails (the wait ran out, or JACK went), with
    /// what they have: each punch-out is written down and each file closed.
    pub fn give_up(&mut self) {
        for track in 0..self.wins.len() {
            for w in std::mem::take(&mut self.wins[track]) {
                self.finish(&w, track);
            }
        }
    }

    /// Goes on with the rings of a new client, the same deck on it: the server went, and came back.
    /// The deck is to be stopped first; windows still open are given up. The new callback and a new
    /// feeder take over the same [`Control`] and [`Requests`].
    pub fn rejoin(&mut self, capture: Capture) {
        self.give_up();
        self.hist.iter_mut().for_each(History::clear);
        self.capture = capture;
        (self.playing, self.clocked) = (false, false);
        // A seek of its own, so the next start is one the callback and the feeder haven't seen.
        self.req_seek = self.req_seek.wrapping_add(1);
        self.feed.request(self.req_seek, 0, 0, false);
    }

    /// Whether the callback rolled in the block, for the seek that's wanted.
    fn rolled(&self, h: &BlockHeader) -> bool {
        h.rolling && self.playing && h.seek == self.req_seek
    }

    /// The block to process next: silent for frames the ring had no room for.
    fn set(&mut self, silent: bool, frames: usize, clocked: bool, q: i64, seek: u32) {
        (self.silent, self.clocked, self.q, self.seek) = (silent, clocked, q, seek);
        if self.zeros.len() < frames {
            self.zeros.resize(frames, 0.0);
        }
    }
}

/// Hands every complete block in the ring to the deck; tracks finds the backend's [`Tracks`].
/// Returns the take position of the last, if there was one. A recorder calls it every few
/// milliseconds, and once more after its client has stopped.
pub fn drain<A: Audio, P: Placing>(deck: &Deck<A>, tracks: impl Fn(&mut A) -> &mut Tracks<P>) -> Option<i64> {
    let mut last_q = None;
    let mut cuts = Vec::new();
    loop {
        let got = deck.with_audio(|a| {
            let t = tracks(a);
            let h = t.capture.read(&mut t.buf)?;
            t.played.copy_from_slice(&h.play_peak);
            let clocked = t.rolled(&h);
            if h.dropped > 0 {
                // The lost frames came just before this block: silence, placed where they
                // belong.
                t.log.warn(format!("{} frames lost (the disk fell behind), filled with silence", h.dropped));
                t.set(true, h.dropped as usize, clocked, h.q - h.dropped as i64, h.seek);
            }
            Some((h, clocked))
        });
        let Some((h, clocked)) = got else { return last_q };
        last_q = Some(h.q);
        if h.dropped > 0 {
            deck.advance_at(h.dropped as usize, clocked, h.q - h.dropped as i64);
        }
        let frames = h.frames as usize;
        if frames == 0 {
            continue;
        }
        cuts.clear();
        deck.with_audio(|a| {
            let t = tracks(a);
            let (time, lost) = (h.frame_time, h.dropped as usize);
            let block = Arrived { frames, lost, time, samples: &t.buf, tracks: t.wins.len() };
            t.placing.arrived(&block, &mut cuts);
        });
        cuts.push(frames);
        let mut from = 0;
        for &to in &cuts {
            if to <= from || to > frames {
                continue;
            }
            let q = h.q + from as i64;
            let clocked = deck.with_audio(|a| {
                let t = tracks(a);
                // Each part is a block of its own, and so is the silence before the first: the deck may have
                // jumped in between, and then this clock is the old place's.
                let clocked = t.rolled(&h);
                (t.at, t.full) = (from, frames);
                t.set(false, to - from, clocked, q, h.seek);
                t.placing.part(from);
                clocked
            });
            deck.advance_at(to - from, clocked, q);
            from = to;
        }
    }
}

pub fn amp_db(a: f32) -> f64 {
    if a <= 0.0 { SILENCE_DB } else { 20.0 * (a as f64).log10() }
}

pub fn peak_db(buf: &[f32]) -> f64 {
    amp_db(buf.iter().fold(0f32, |p, v| p.max(v.abs())))
}

#[cfg(test)]
mod tests;
