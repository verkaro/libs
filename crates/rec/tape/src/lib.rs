//! A project's takes as the deck's backends see them: where a block of a recording track is
//! written, and where a playing track is read. The simulated and the JACK backend share it.
//! Every method takes `&self`: the backend's loop, the deck (through [`Tape::store`]) and the
//! status readers can share one Tape.
//!
//! Moved in from Dexter's `crates/tape` on 2026-12-31 (`VENDORED.md`), so vkro's recorder keeps its takes the
//! same way. The documents named as `docs/…` here are Dexter's. What fails is `rec_project::Error`, its words as
//! they stand: they're what the person at the deck is told.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rec_deck::{OnReel, Reverted, Source, Store};
use rec_log::Log;
use rec_project::{Error, Project, Take};

mod passing;
mod scenes;
mod settings;
mod trash;
pub use passing::{Passing, PassingThread};
pub use scenes::Scenes;
pub use settings::{Desk, TrackChanges};
pub use trash::take_op;

/// Loads a take afresh from the disk.
type Loader = dyn Fn(u32) -> Result<Take, Error> + Send + Sync;

/// An open project's takes.
pub struct Tape {
    state: Mutex<State>,
    log: Arc<Log>,
    /// Loads a take afresh from the disk, as the playback reader does ([`Tape::read_back`]).
    loader: Arc<Loader>,
}

struct State {
    /// The project's rate, its track count, and the take after its last.
    rate: u32,
    tracks: usize,
    /// Each of the engine's tracks' slot in the takes (its number less 1): hidden tracks keep
    /// theirs, so the engine's track i isn't always the takes' track i.
    slots: Vec<usize>,
    next_id: u32,
    /// The loaded takes, by number (with new ones as they're made).
    takes: BTreeMap<u32, Take>,
    /// The ones on disk when the tape opened, in order.
    ids: Vec<u32>,
    /// The take being recorded or played.
    cur: u32,
    synced: Option<Instant>,
    durable: Option<Instant>,
    /// The latest error, reported once until another comes.
    err_shown: String,
    /// Makes takes that aren't on disk yet.
    new_take: Box<dyn Fn(u32) -> Take + Send>,
    /// How the backend places what it records ([`rec_project::Segment::placed`]).
    placed: String,
    /// The project, for `takes.txt`; the reel each take is on (`docs/reel.md`), and those written
    /// there: a take's is, once there's something in it.
    dir: PathBuf,
    reels: BTreeMap<u32, u32>,
    kept: BTreeMap<u32, u32>,
    /// The takes in the trash when the tape opened.
    trashed: Vec<OnReel>,
}

/// The deck's start, from [`Tape::deck_takes`]: the config's `takes`, `current`, `next_id` and
/// `safe`.
pub struct Start {
    pub takes: Vec<rec_deck::Take>,
    pub current: u32,
    pub next_id: u32,
    pub safe: bool,
    /// Each reel's length, and the takes in the trash (the config's `reel` and `trashed`).
    pub reel: i64,
    pub trashed: Vec<OnReel>,
}

impl Tape {
    /// Loads the project's takes, and reports what's wrong with them to the log.
    pub fn open(p: &Project, log: Arc<Log>) -> Result<Arc<Tape>, Error> {
        let mut takes = BTreeMap::new();
        let mut ids = Vec::new();
        for tk in p.takes()? {
            for pr in &tk.problems {
                log.warn(format!("take{:02}: left out: {pr}", tk.id));
            }
            let n = tk.tracks();
            let listed = p.config().tracks.len().max(p.tracks().len());
            if n > listed {
                log.warn(format!(
                    "take{:02} has {n} tracks, the track list {listed}: tracks {}-{n} of it aren't played. Add them to the track list to hear them.",
                    tk.id,
                    listed + 1
                ));
            }
            ids.push(tk.id);
            takes.insert(tk.id, tk);
        }
        let (reels, trashed) = on_reels(p, &takes, &log);
        // New takes are made from what the project shares with its takes, so the tape doesn't
        // borrow the project.
        let maker = p.take_maker();
        Ok(Arc::new(Tape {
            state: Mutex::new(State {
                rate: p.rate(),
                tracks: p.tracks().len(),
                slots: p.slots(),
                next_id: p.next_take_id(),
                takes,
                ids,
                cur: 0,
                synced: None,
                durable: None,
                err_shown: String::new(),
                new_take: Box::new(maker),
                placed: String::new(),
                dir: p.dir().to_path_buf(),
                kept: reels.clone(),
                reels,
                trashed,
            }),
            log,
            loader: Arc::new(p.take_loader()),
        }))
    }

    /// A stretch of take id as it plays back (fades and all), read afresh from the disk: each of
    /// the engine's tracks asked for, frames from pos. None if it can't be read. For TRIM's quiet
    /// (`docs/trim.md`).
    pub fn read_back(&self, take: u32, tracks: &[usize], pos: i64, frames: usize) -> Option<Vec<Vec<f32>>> {
        let slots: Vec<usize> = {
            let st = self.lock();
            tracks.iter().map(|&i| st.slot(i)).collect()
        };
        let mut tk = (self.loader)(take).ok()?;
        let out = slots
            .iter()
            .map(|&s| {
                let mut b = vec![0.0; frames];
                tk.read(s, pos, &mut b).ok().map(|_| b)
            })
            .collect();
        let _ = tk.close();
        out
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Where the deck starts ([`Start`]). On a project whose last take has audio on it and can
    /// be loaded, that take, with SAFE on: a restarted engine stays where the work was, and
    /// nothing can be recorded over it until SAFE is lifted. Otherwise a new empty take after
    /// the last, as a recorder would.
    pub fn deck_takes(&self) -> Start {
        let s = self.lock();
        let mut takes: Vec<rec_deck::Take> = s.ids.iter().map(|id| s.deck_take(&s.takes[id])).collect();
        let (reel, trashed) = (rec_deck::reel_length(s.rate), s.trashed.clone());
        let last = takes.last().filter(|t| t.refuse.is_empty() && t.recorded.contains(&true));
        if let Some(t) = last {
            let current = t.id;
            return Start { takes, current, next_id: s.next_id, safe: true, reel, trashed };
        }
        let on = takes.last().map_or(1, |t| t.reel);
        takes.push(rec_deck::Take { id: s.next_id, reel: on, ..rec_deck::Take::default() });
        drop(s);
        self.lock().reels.insert(takes[takes.len() - 1].id, on);
        let current = takes[takes.len() - 1].id;
        Start { takes, current, next_id: current + 1, safe: false, reel, trashed }
    }

    /// Lets go of take id, which has gone into the trash: its files are closed.
    pub fn forget(&self, id: u32) {
        let mut s = self.lock();
        if let Some(mut tk) = s.takes.remove(&id) {
            let _ = tk.close();
        }
        s.ids.retain(|&i| i != id);
    }

    /// Loads take id afresh from the disk, back from the trash, and gives it as the deck keeps
    /// it.
    pub fn reload(&self, id: u32) -> Result<rec_deck::Take, Error> {
        let tk = (self.loader)(id)?;
        let mut s = self.lock();
        let dt = s.deck_take(&tk);
        s.takes.insert(id, tk);
        if !s.ids.contains(&id) {
            s.ids.push(id);
            s.ids.sort_unstable();
        }
        Ok(dt)
    }

    /// The project's rate.
    pub fn rate(&self) -> u32 {
        self.lock().rate
    }

    /// Does one block of one track: records samples while src is Record, ends the track's
    /// segment when it stops recording, and for Tape fills out from the take (None skips
    /// reading, for a backend that plays the take by other means).
    pub fn track(
        &self,
        take: u32,
        track: usize,
        pos: i64,
        src: Source,
        samples: &[f32],
        out: Option<&mut [f32]>,
    ) {
        let mut s = self.lock();
        let mut errs = Vec::new();
        if take != s.cur {
            // The deck has moved on: close the previous take.
            let cur = s.cur;
            if let Some(old) = s.takes.get_mut(&cur) {
                errs.push(old.close());
            }
            s.cur = take;
        }
        let track = s.slot(track);
        if src == Source::Record {
            errs.push(s.keep_reel(take));
        }
        let tk = s.placed_take(take, None);
        if src != Source::Record && tk.recording(track) {
            errs.push(tk.end(track)); // punched out
        }
        match (src, out) {
            (Source::Record, _) => errs.push(tk.write(track, pos, samples)),
            (Source::Tape, Some(out)) => errs.push(tk.read(track, pos, out)),
            _ => {}
        }
        drop(s);
        for e in errs {
            self.check(e);
        }
    }

    /// Records samples for track at take position pos, for a backend that places recordings by
    /// its own clock (see [`Tape::track`] for one that doesn't). A write that doesn't carry on
    /// from the track's last one starts a new segment.
    pub fn write(&self, take: u32, track: usize, pos: i64, samples: &[f32]) {
        self.write_as(take, track, pos, samples, None);
    }

    /// Writes as [`Tape::write`] does, for a backend whose place is known block by block, and apart for
    /// each track: placed is how this block is placed, in place of [`Tape::set_placed`]'s word. Another
    /// word than the track's last block's starts a new file at pos, in the same punch and the same pass;
    /// `marker 700 moved +6` says the place moved there, and the two are joined hard
    /// ([`rec_project::Take::read`]). The same word again starts nothing.
    pub fn write_placed(&self, take: u32, track: usize, pos: i64, samples: &[f32], placed: &str) {
        self.write_as(take, track, pos, samples, Some(placed));
    }

    fn write_as(&self, take: u32, track: usize, pos: i64, samples: &[f32], placed: Option<&str>) {
        let mut s = self.lock();
        let track = s.slot(track);
        let r = s.keep_reel(take).and_then(|()| s.placed_take(take, placed).write(track, pos, samples));
        drop(s);
        self.check(r);
    }

    /// Writes as [`Tape::write`] does, for an import: what it writes isn't placed against
    /// anything that played.
    pub fn import(&self, take: u32, track: usize, pos: i64, samples: &[f32]) {
        let mut s = self.lock();
        let track = s.slot(track);
        let kept = s.keep_reel(take);
        let tk = s.get(take);
        tk.placed.clear();
        tk.no_pass(); // REVERT takes back recordings, not imports
        let r = kept.and_then(|()| tk.write(track, pos, samples));
        drop(s);
        self.check(r);
    }

    /// How the backend places what it records from now on: `loopback +6`, `jack 46`
    /// ([`rec_project::Segment::placed`]).
    pub fn set_placed(&self, placed: &str) {
        self.lock().placed = placed.to_string();
    }

    /// Starts a punch's file for track in take, playing from its in-point `from`: what's
    /// written before `from` is a handle (`docs/fades.md`).
    pub fn begin(&self, take: u32, track: usize, from: i64) {
        let mut s = self.lock();
        let track = s.slot(track);
        let r = s.get(take).begin(track, from);
        drop(s);
        self.check(r);
    }

    /// The out-point of the punch track is recording in take; what follows is a handle.
    pub fn punch_out(&self, take: u32, track: usize, until: i64) {
        let mut s = self.lock();
        let track = s.slot(track);
        let r = s.get(take).punch_out(track, until);
        drop(s);
        self.check(r);
    }

    /// Closes track's segment in take, if one is open.
    pub fn end(&self, take: u32, track: usize) {
        let mut s = self.lock();
        let track = s.slot(track);
        let r = s.get(take).end(track);
        drop(s);
        self.check(r);
    }

    /// Keeps the open files' headers current (every second) and on the disk (every 5 seconds),
    /// so a crash loses at most a second.
    pub fn sync(&self) {
        let mut s = self.lock();
        let now = Instant::now();
        if s.synced.is_some_and(|t| now - t < Duration::from_secs(1)) {
            return;
        }
        let durable = s.durable.is_none_or(|t| now - t >= Duration::from_secs(5));
        let errs: Vec<_> = s.takes.values_mut().map(|tk| tk.sync(durable)).collect();
        s.synced = Some(now);
        if durable {
            s.durable = Some(now);
        }
        drop(s);
        for e in errs {
            self.check(e);
        }
    }

    /// The latest error, or empty.
    pub fn write_error(&self) -> String {
        self.lock().err_shown.clone()
    }

    /// Reports an error to the deck's screens, once until a different one comes.
    fn check(&self, r: Result<(), Error>) {
        let Err(e) = r else { return };
        let mut s = self.lock();
        let same = e.0 == s.err_shown;
        s.err_shown = e.0.clone();
        drop(s);
        if !same {
            self.log.warn(e.0);
        }
    }

    /// Ends any recording and closes every file.
    pub fn close(&self) -> Result<(), Error> {
        let mut s = self.lock();
        let errs: Vec<String> = s.takes.values_mut().filter_map(|tk| tk.close().err()).map(|e| e.0).collect();
        if errs.is_empty() { Ok(()) } else { Err(Error(errs.join("\n"))) }
    }

    /// The deck's store for marks: they go into the take's `markers.txt`.
    pub fn store(self: &Arc<Tape>) -> Box<dyn Store> {
        Box::new(Marks(self.clone()))
    }

    /// The project's track count, as the tape was opened with.
    pub fn tracks(&self) -> usize {
        self.lock().tracks
    }
}

impl State {
    /// The engine's track i's slot in the takes.
    fn slot(&self, i: usize) -> usize {
        self.slots.get(i).copied().unwrap_or(i)
    }

    /// The engine's tracks with audio on them in tk.
    fn recorded(&self, tk: &Take) -> Vec<bool> {
        let on: std::collections::BTreeSet<usize> =
            tk.segments.iter().filter(|g| g.frames > 0).map(|g| g.track).collect();
        (0..self.slots.len()).map(|i| on.contains(&self.slot(i))).collect()
    }

    /// tk as the deck keeps it. A take at another sample rate than the project's is listed with
    /// its true length, but can't be loaded: there's no resampling.
    fn deck_take(&self, tk: &Take) -> rec_deck::Take {
        let (rate, r, id) = (self.rate as i64, tk.rate() as i64, tk.id);
        let mut dt = rec_deck::Take {
            id,
            length: tk.length(),
            marks: tk.marks.clone(),
            // A mark's note: one only a mark has (a stale line, cut off by a crash, is left).
            notes: tk
                .notes
                .iter()
                .filter(|(p, _)| tk.marks.contains(p))
                .map(|(&p, n)| (p, n.clone()))
                .collect(),
            refuse: String::new(),
            lat: tk.lat().unwrap_or_default().to_string(),
            recorded: self.recorded(tk),
            reel: self.reels.get(&id).copied().unwrap_or(1),
            revert: false,
        };
        if r != rate {
            dt.length = dt.length * rate / r;
            dt.marks = tk.marks.iter().map(|m| m * rate / r).collect();
            dt.notes = dt.notes.into_iter().map(|(p, n)| (p * rate / r, n)).collect();
            dt.refuse =
                format!("take {id} is {} kHz, the project {} kHz", r as f64 / 1000.0, rate as f64 / 1000.0);
        }
        dt
    }

    /// Writes which reel take id is on, if that isn't written yet: before the first of it is.
    fn keep_reel(&mut self, id: u32) -> Result<(), Error> {
        let Some(&reel) = self.reels.get(&id) else { return Ok(()) };
        if self.kept.get(&id) == Some(&reel) {
            return Ok(());
        }
        self.kept.insert(id, reel); // tried once: an error isn't one a block
        rec_project::set_reel(&self.dir, id, reel)
    }

    /// Take id, made if need be.
    fn get(&mut self, id: u32) -> &mut Take {
        let make = &self.new_take;
        self.takes.entry(id).or_insert_with(|| make(id))
    }

    /// Take id, placing what's recorded into it next as placed says, or else as the backend does.
    fn placed_take(&mut self, id: u32, placed: Option<&str>) -> &mut Take {
        let make = &self.new_take;
        let tk = self.takes.entry(id).or_insert_with(|| make(id));
        let placed = placed.unwrap_or(&self.placed);
        if tk.placed != placed {
            tk.placed.clear();
            tk.placed.push_str(placed);
        }
        tk
    }
}

/// The reel each take of p is on, those in the trash too, and the trash's lengths. A take from
/// before reels is put on one now, in order: the reel of the take before it if it fits there,
/// else the next.
fn on_reels(p: &Project, takes: &BTreeMap<u32, Take>, log: &Log) -> (BTreeMap<u32, u32>, Vec<OnReel>) {
    let (dir, rate) = (p.dir(), p.rate() as i64);
    let length = |tk: &Take| tk.length() * rate / (tk.rate() as i64).max(1);
    let gone: BTreeMap<u32, i64> = (rec_project::trashed(dir).into_iter())
        .map(|id| (id, rec_project::read_trashed_take(dir, id).map_or(0, |tk| length(&tk))))
        .collect();
    let mut all: BTreeMap<u32, i64> = takes.iter().map(|(&id, tk)| (id, length(tk))).collect();
    all.extend(&gone);
    let mut reels = rec_project::reels(dir);
    reels.retain(|id, _| all.contains_key(id));
    let full = rec_deck::reel_length(p.rate());
    let mut last = 1;
    for (&id, &len) in &all {
        if !reels.contains_key(&id) {
            let used: i64 = all.iter().filter(|(i, _)| reels.get(i) == Some(&last)).map(|(_, l)| l).sum();
            if used > 0 && used + len > full {
                last = reels.values().max().map_or(1, |r| r + 1);
            }
            reels.insert(id, last);
            if let Err(e) = rec_project::set_reel(dir, id, last) {
                log.warn(e.0);
            }
        }
        last = reels[&id];
    }
    let trashed = gone.iter().map(|(&take, &length)| OnReel { take, reel: reels[&take], length }).collect();
    (reels, trashed)
}

struct Marks(Arc<Tape>);

impl Store for Marks {
    fn mark(&mut self, take: u32, pos: i64) -> Result<(), String> {
        let mut s = self.0.lock();
        s.keep_reel(take).and_then(|()| s.get(take).add_mark(pos)).map_err(|e| e.0)
    }

    fn unmark(&mut self, take: u32, pos: i64) -> Result<(), String> {
        self.0.lock().get(take).remove_mark(pos).map_err(|e| e.0)
    }

    fn note(&mut self, take: u32, pos: i64, note: &str) -> Result<(), String> {
        self.0.lock().get(take).set_note(pos, note).map_err(|e| e.0)
    }

    fn pass(&mut self, take: u32) {
        self.0.lock().get(take).new_pass();
    }

    fn on_reel(&mut self, take: u32, reel: u32) {
        self.0.lock().reels.insert(take, reel);
    }

    fn revert(&mut self, take: u32) -> Result<Reverted, String> {
        let mut s = self.0.lock();
        let tk = s.get(take);
        let files = tk.revert().map_err(|e| e.0)?;
        let length = tk.length();
        let tk = &s.takes[&take];
        Ok(Reverted { files, length, recorded: s.recorded(tk) })
    }
}

#[cfg(test)]
mod tests;
