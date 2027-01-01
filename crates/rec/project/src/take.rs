//! One take directory: its segments, its index (`segments.txt`), its marks, their notes
//! (`notes.txt`) and its `info.txt`.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use core_time::Local;
use file_wav::{MAX_DATA, Reader, Writer};

use crate::{Error, Shared, append_lines, name};

const INDEX_NAME: &str = "segments.txt";
const MARKERS_NAME: &str = "markers.txt";
const NOTES_NAME: &str = "notes.txt";

const INFO_NAME: &str = "info.txt";

/// A take's directory name, e.g. `take07`.
pub(crate) fn dir_name(id: u32) -> String {
    format!("take{id:02}")
}

/// One file of one track, placed at a position in the take.
pub struct Segment {
    /// 0-based.
    pub track: usize,
    /// Its name in the take directory.
    pub file: String,
    /// The take position of its first frame.
    pub at: i64,
    pub frames: i64,
    /// Where it starts to play: after `at` when it has a handle before a punch-in
    /// (`docs/fades.md`).
    pub from: i64,
    /// Where it stops playing, when that's before its end: a punch-out, with a handle after it.
    pub until: Option<i64>,
    /// When recording it began, if known.
    pub started: Option<Local>,
    /// How it was placed against what played (`docs/kiosk.md`): `loopback +6` (by JACK's
    /// figures and the loopback measured at that start of JACK), `jack 46` (by JACK's figures
    /// alone, whose extra `-I`/`-O` were 46; `23/24` when they differ), or empty: not said
    /// (recorded before this was written down, imported, or simulated). vkro's are `marker 694`,
    /// `recalled 694` and `jack 512`, and `marker 700 moved +6` for a file begun because the place
    /// moved there in the recording: it's joined hard to the one before it ([`Take::read`]).
    pub placed: String,
    /// The recording pass it was made in ([`Take::new_pass`]); 0: none (loaded from the disk,
    /// or imported).
    pub pass: u32,
    /// The word it was begun under, as the backend told it ([`Take::write`]).
    told: String,
    /// The punch (or plain recording) it's part of: the files a change of word split it into share it.
    /// 0: loaded from the disk.
    punch: u32,
    /// The file it carried on from, when it was begun because its place moved.
    after: Option<String>,
    /// While it's being recorded.
    w: Option<Writer>,
    /// Opened on the first read.
    r: Option<Reader>,
}

impl Segment {
    /// Where it plays: from its in-point to its out-point, or all of it.
    pub fn plays(&self) -> (i64, i64) {
        let end = self.at + self.frames;
        (self.from.clamp(self.at, end), self.until.unwrap_or(end).clamp(self.at, end))
    }
}

impl std::fmt::Debug for Segment {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.debug_struct("Segment")
            .field("track", &self.track)
            .field("file", &self.file)
            .field("at", &self.at)
            .field("frames", &self.frames)
            .field("from", &self.from)
            .field("until", &self.until)
            .field("recording", &self.w.is_some())
            .finish()
    }
}

/// What a word says of a file begun because its place moved in the recording: `marker 700 moved +6`.
const MOVED: &str = " moved ";

fn moved(placed: &str) -> bool {
    placed.contains(MOVED)
}

/// Where a segment plays in [`Take::read`], and the one it's joined hard to, if its place moved.
struct Playing {
    i: usize,
    a: i64,
    b: i64,
    after: Option<usize>,
}

/// One take directory. The recording side and the playback side each load their own.
pub struct Take {
    pub id: u32,
    pub dir: PathBuf,
    /// Oldest first; where they overlap, the later one plays.
    pub segments: Vec<Segment>,
    /// Positions, sorted when loaded; [`Take::add_mark`] appends.
    pub marks: Vec<i64>,
    /// The marks' notes (`docs/screen.md`), by position: the last line of `notes.txt` for a
    /// position counts, and an empty one removes it. Only a mark's is ever written.
    pub notes: BTreeMap<i64, String>,
    /// Files left out because they can't be read.
    pub problems: Vec<String>,
    /// Files left out because their recording was reverted ([`Take::revert`]): still on the
    /// disk, never played or exported.
    pub reverted: Vec<String>,
    /// How what's written next is placed ([`Segment::placed`]). It can change from one write to the
    /// next, and from track to track ([`Take::write`]).
    pub placed: String,

    p: Arc<Shared>,
    /// Track → index in segments of the one being recorded.
    open: BTreeMap<usize, usize>,
    /// Track → the in-point of the punch its next file starts ([`Take::begin`]).
    pending: BTreeMap<usize, i64>,
    /// The files' sample rate; 0 while there are none.
    rate: u32,
    /// The recording pass new files belong to, 0 for none; and the last one begun.
    pass: u32,
    passes: u32,
    /// The punches begun, for [`Segment::punch`].
    punches: u32,
    /// Where a segment ends and the next begins. Tests lower it.
    pub(crate) max_segment: u64,
}

impl Take {
    pub(crate) fn new(p: Arc<Shared>, id: u32) -> Take {
        Take {
            id,
            dir: p.dir.join(dir_name(id)),
            segments: Vec::new(),
            marks: Vec::new(),
            notes: BTreeMap::new(),
            problems: Vec::new(),
            reverted: Vec::new(),
            placed: String::new(),
            p,
            open: BTreeMap::new(),
            pending: BTreeMap::new(),
            rate: 0,
            pass: 0,
            passes: 0,
            punches: 0,
            max_segment: MAX_DATA,
        }
    }

    pub(crate) fn load(p: Arc<Shared>, id: u32) -> Result<Take, Error> {
        let mut t = Take::new(p, id);
        let index = t.dir.join(INDEX_NAME);
        match fs::read_to_string(&index) {
            Ok(text) => {
                for line in text.lines() {
                    if let Some(mut s) = parse_index_line(line) {
                        // A file is made only where none is, so a file listed again is the one
                        // the later line made: one file, one segment, where that line says.
                        t.segments.retain(|x| x.file != s.file);
                        if moved(&s.placed) {
                            s.after = t.segments.iter().rfind(|x| x.track == s.track).map(|x| x.file.clone());
                        }
                        t.segments.push(s);
                    } else if let Some((file, until)) = parse_until_line(line)
                        && let Some(s) = t.segments.iter_mut().rev().find(|s| s.file == file)
                    {
                        s.until = Some(until);
                    } else if let Some(file) = parse_reverted_line(line)
                        && let Some(i) = t.segments.iter().rposition(|s| s.file == file)
                    {
                        t.reverted.push(t.segments.remove(i).file);
                    }
                }
            }
            // A take with only marks, or cut off by a crash before its first index line (then
            // its one file is empty: the index is on disk before any audio is written).
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(Error::io(&index, e)),
        }
        // A file that can't be read (cut off by a crash as it was made, say) leaves only itself
        // out: the rest of the take, and the project, still open.
        let mut ok = Vec::new();
        for mut s in std::mem::take(&mut t.segments) {
            let r = match Reader::open(t.dir.join(&s.file)) {
                Ok(r) => r,
                Err(e) => {
                    t.problems.push(read_problem(&s.file, e));
                    continue;
                }
            };
            s.frames = r.frames() as i64;
            let rate = r.rate();
            if t.rate == 0 {
                t.rate = rate;
            } else if rate != t.rate {
                t.problems.push(format!("{} is {rate} Hz, the take's other files {} Hz", s.file, t.rate));
                continue;
            }
            ok.push(s);
        }
        t.segments = ok;

        if let Ok(text) = fs::read_to_string(t.dir.join(MARKERS_NAME)) {
            // In order: an unmark removes a mark made before it.
            for m in text.lines().filter_map(parse_mark_line) {
                match m {
                    Marker::Mark(pos) => t.marks.push(pos),
                    Marker::Unmark(pos) => {
                        if let Some(i) = t.marks.iter().position(|&p| p == pos) {
                            t.marks.remove(i);
                        }
                    }
                }
            }
            t.marks.sort_unstable();
        }
        if let Ok(text) = fs::read_to_string(t.dir.join(NOTES_NAME)) {
            for (pos, note) in text.lines().filter_map(parse_note_line) {
                if note.is_empty() {
                    t.notes.remove(&pos);
                } else {
                    t.notes.insert(pos, note);
                }
            }
        }
        Ok(t)
    }

    /// The take's sample rate: its files', or the project's if it has none.
    pub fn rate(&self) -> u32 {
        if self.rate != 0 { self.rate } else { self.p.rate() }
    }

    /// The highest track number (1-based) the take has audio for.
    pub fn tracks(&self) -> usize {
        self.segments.iter().map(|s| s.track + 1).max().unwrap_or(0)
    }

    /// The end of the last frame that plays (a handle after a punch-out doesn't count).
    pub fn length(&self) -> i64 {
        self.segments.iter().map(|s| s.plays().1).max().unwrap_or(0)
    }

    fn make_dir(&self) -> Result<(), Error> {
        match fs::create_dir(&self.dir) {
            Err(e) if e.kind() != io::ErrorKind::AlreadyExists => Err(Error::io(&self.dir, e)),
            _ => Ok(()),
        }
    }

    /// Starts a punch's file for track: it ends the one being recorded, if any, and the next
    /// write starts a file that plays from the in-point `from` (the audio before it is a
    /// handle, `docs/fades.md`).
    pub fn begin(&mut self, track: usize, from: i64) -> Result<(), Error> {
        self.end(track)?;
        self.pending.insert(track, from);
        Ok(())
    }

    /// Begins a recording pass (a track starts to record, where none was): the files made from now on, until the next pass,
    /// are the ones [`Take::revert`] takes back.
    pub fn new_pass(&mut self) {
        self.passes += 1;
        self.pass = self.passes;
    }

    /// Files made from now on belong to no pass (an import), until the next.
    pub fn no_pass(&mut self) {
        self.pass = 0;
    }

    /// Takes back the last recording pass, if its files are still in the take: they stay on the
    /// disk, but play no more and aren't exported. A `reverted` line for each is appended to
    /// the index. Returns their names, none if there's nothing to take back. Refused while a
    /// file is still being written (a JACK recording's tail, just after STOP).
    pub fn revert(&mut self) -> Result<Vec<String>, Error> {
        if !self.open.is_empty() {
            return Err(Error("still writing the recording: try again".into()));
        }
        let last = self.passes;
        if last == 0 || !self.segments.iter().any(|s| s.pass == last) {
            return Ok(Vec::new());
        }
        let now = Local::now().time();
        let mut b = String::new();
        for s in self.segments.iter().filter(|s| s.pass == last) {
            let _ = writeln!(b, "{}  reverted  ({now})", s.file);
        }
        append_lines(&self.dir.join(INDEX_NAME), &b, false, true)?;
        let (gone, kept) = std::mem::take(&mut self.segments).into_iter().partition(|s| s.pass == last);
        self.segments = kept;
        let gone: Vec<String> = gone.into_iter().map(|s: Segment| s.file).collect();
        self.reverted.extend(gone.iter().cloned());
        self.write_info();
        Ok(gone)
    }

    /// Where the punch track is recording stops playing: its out-point. The file goes on for
    /// a handle after it. It's written down at once, as a line of its own in the index. A punch
    /// whose place has moved is in several files: each that goes past the out-point stops there.
    pub fn punch_out(&mut self, track: usize, until: i64) -> Result<(), Error> {
        let Some(&i) = self.open.get(&track) else { return Ok(()) };
        let punch = self.segments[i].punch;
        let mut b = String::new();
        for (j, s) in self.segments.iter_mut().enumerate() {
            if j == i || (s.punch == punch && s.until != Some(until) && s.at + s.frames > until) {
                s.until = Some(until);
                let _ = writeln!(b, "{}  until {until}", s.file);
            }
        }
        append_lines(&self.dir.join(INDEX_NAME), &b, false, true)
    }

    /// Records samples for track at take position pos. A write that doesn't carry on from where
    /// the track's segment ended (a new punch-in, a new pass, or the size limit) starts a new
    /// segment. So does one under another word ([`Take::placed`]) than the segment was begun
    /// under, though it carries straight on: that one is still the same punch and the same pass,
    /// with the same in-point and out-point. If the word says it `moved`, the two are joined hard.
    pub fn write(&mut self, track: usize, pos: i64, samples: &[f32]) -> Result<(), Error> {
        let mut split = None;
        if let Some(&i) = self.open.get(&track) {
            let s = &self.segments[i];
            let w = s.w.as_ref().expect("an open segment has a writer");
            let continues = s.at + w.frames() as i64 == pos;
            let fits = w.data_bytes() + samples.len() as u64 * w.bytes_per_frame() <= self.max_segment;
            let reworded = s.told != self.placed;
            if reworded {
                split = Some(i);
            }
            if reworded || !continues || !fits {
                self.end(track)?;
            }
        }
        let i = match self.open.get(&track) {
            Some(&i) => i,
            None => self.new_segment(track, pos, split)?,
        };
        let s = &mut self.segments[i];
        let w = s.w.as_mut().unwrap();
        let result = w.write(samples);
        s.frames = w.frames() as i64;
        result.map_err(|e| Error::io(w.path(), e))
    }

    /// Creates the track's next file, and adds it to the index. Returns its index in segments.
    /// split is the segment it takes over from, in the same punch, when the word changed.
    fn new_segment(&mut self, track: usize, pos: i64, split: Option<usize>) -> Result<usize, Error> {
        let Some(t) = self.p.tracks.iter().find(|t| t.number == track + 1) else {
            return Err(Error(format!("no track {}", track + 1)));
        };
        self.make_dir()?;
        let base = &t.file;
        let mut s = Segment {
            track,
            file: String::new(),
            at: pos,
            frames: 0,
            from: pos,
            until: None,
            started: Some(Local::now()),
            placed: self.placed.clone(),
            pass: self.pass,
            told: self.placed.clone(),
            punch: 0,
            after: None,
            w: None,
            r: None,
        };
        if let Some(i) = split {
            let was = &self.segments[i];
            s.from = was.from.max(pos);
            (s.until, s.pass, s.punch) = (was.until, was.pass, was.punch);
            s.after = moved(&s.placed).then(|| was.file.clone());
        } else {
            s.from = self.pending.remove(&track).unwrap_or(pos).max(pos);
            self.punches += 1;
            s.punch = self.punches;
            // Nothing for it to have moved from, though the backend still says so: a later punch in
            // the same pass fades in as any other.
            if let Some((place, _)) = s.placed.split_once(MOVED) {
                s.placed = place.to_string();
            }
        }
        for n in 1.. {
            s.file = if n == 1 { format!("{base}.wav") } else { format!("{base}.{n}.wav") };
            match Writer::create(self.dir.join(&s.file), self.p.rate(), crate::FORMAT) {
                Ok(w) => {
                    s.w = Some(w);
                    break;
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(Error::io(&self.dir.join(&s.file), e)),
            }
        }
        if let Err(e) = self.append_index(&s) {
            // The file stays, empty and out of the index.
            let _ = s.w.take().unwrap().close();
            return Err(e);
        }
        self.segments.push(s);
        let i = self.segments.len() - 1;
        self.open.insert(track, i);
        self.write_info();
        Ok(i)
    }

    fn append_index(&self, s: &Segment) -> Result<(), Error> {
        let path = self.dir.join(INDEX_NAME);
        let mut b = String::new();
        if fs::metadata(&path).map_or(true, |m| m.len() == 0) {
            b.push_str("# Segments of this take, oldest first. Where two overlap, the later one plays.\n");
        }
        let _ = write!(b, "{:<30}  track {}  at {}", s.file, s.track + 1, s.at);
        if s.from != s.at {
            let _ = write!(b, "  from {}", s.from);
        }
        if let Some(t) = s.started {
            let _ = write!(b, "  started {}", t.date_time());
        }
        if !s.placed.is_empty() {
            let _ = write!(b, "  placed {}", s.placed);
        }
        b.push('\n');
        if let Some(until) = s.until {
            let _ = writeln!(b, "{}  until {until}", s.file); // begun in a punch's tail, or near it
        }
        append_lines(&path, &b, true, true)
    }

    /// Closes the segment track is recording, if any.
    pub fn end(&mut self, track: usize) -> Result<(), Error> {
        let Some(i) = self.open.remove(&track) else { return Ok(()) };
        let s = &mut self.segments[i];
        let w = s.w.take().unwrap();
        s.frames = w.frames() as i64;
        let result = w.close().map_err(|e| Error(e.to_string()));
        self.write_info();
        result
    }

    /// Whether track has a segment open.
    pub fn recording(&self, track: usize) -> bool {
        self.open.contains_key(&track)
    }

    /// Writes out what's buffered and updates the open files' headers. With durable, it also
    /// waits for the disk. Every file is synced even when one fails.
    pub fn sync(&mut self, durable: bool) -> Result<(), Error> {
        let mut errs = Vec::new();
        for &i in self.open.values() {
            let w = self.segments[i].w.as_mut().unwrap();
            if let Err(e) = w.sync(durable) {
                errs.push(format!("{}: {e}", w.path().display()));
            }
        }
        joined(errs)
    }

    /// Ends every open segment and closes the files being read.
    pub fn close(&mut self) -> Result<(), Error> {
        let tracks: Vec<usize> = self.open.keys().copied().collect();
        let errs: Vec<String> = tracks.into_iter().filter_map(|t| self.end(t).err()).map(|e| e.0).collect();
        for s in &mut self.segments {
            s.r = None;
        }
        joined(errs)
    }

    /// Fills out with track's audio from take position pos: from the latest segment that plays
    /// at each frame, and silence where none does. Where that changes from one file to another,
    /// or to or from silence, the two overlap in a short equal-power fade (`crossfade_ms`,
    /// `docs/fades.md`), centred on the change where both have the audio (a punch's handles),
    /// else moved to where they do. The files themselves are never changed. Segments still
    /// being recorded read as silence.
    ///
    /// Where a recording's place moved (`placed marker 700 moved +6`), its two files are joined hard: the
    /// later from its first frame where they overlap, and silence for the gap where they don't meet,
    /// whatever else is on the track there.
    pub fn read(&mut self, track: usize, pos: i64, out: &mut [f32]) -> Result<(), Error> {
        out.fill(0.0);
        let end = pos + out.len() as i64;
        let fade = (self.p.crossfade_ms() * self.rate() as f64 / 1000.0).round() as i64;
        // Far enough either side that every fade reaching [pos, end) is placed as it would be
        // from any other read: the same audio whatever the block.
        let (lo, hi) = (pos - 2 * fade, end + 2 * fade);
        let segs: Vec<Playing> = (0..self.segments.len())
            .filter(|&i| self.segments[i].track == track)
            .filter_map(|i| self.playing(i))
            .filter(|s| s.a < hi && s.b > lo)
            .collect();

        // The runs heard: the latest file playing, or silence (None), between changes.
        let mut cuts = vec![lo, hi];
        for s in &segs {
            cuts.extend([s.a, s.b].into_iter().filter(|&x| lo < x && x < hi));
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut runs: Vec<(i64, i64, Option<usize>)> = Vec::new();
        for w in cuts.windows(2) {
            let who = segs.iter().rev().find(|s| s.a <= w[0] && w[0] < s.b).map(|s| s.i);
            match runs.last_mut() {
                Some(r) if r.2 == who => r.1 = w[1],
                _ => runs.push((w[0], w[1], who)),
            }
        }

        for &(a, b, who) in &runs {
            let (a, b) = (a.max(pos), b.min(end));
            if let Some(i) = who
                && a < b
            {
                self.raw(i, a, &mut out[(a - pos) as usize..(b - pos) as usize])?;
            }
        }
        if fade == 0 {
            return Ok(());
        }
        let (mut xs, mut ys) = (Vec::new(), Vec::new());
        for k in 1..runs.len() {
            let ((x0, _, x), (_, y1, y)) = (runs[k - 1], runs[k]);
            let at = runs[k].0;
            let y_plays = y.and_then(|i| segs.iter().find(|s| s.i == i));
            let moved_here = y_plays.is_some_and(|s| s.a == at && s.after.is_some() && s.after == x);
            if moved_here || self.carries_on(x, y, at) {
                continue;
            }
            // Where both sides have audio, within the two runs; silence has it everywhere.
            let x_end = x.map_or(i64::MAX, |i| self.segments[i].at + self.segments[i].frames);
            let y_start = y_plays.map_or(i64::MIN, |s| s.a.min(self.segments[s.i].at));
            let (min, max) = (x0.max(y_start), y1.min(x_end));
            let len = fade.min(max - min);
            if len <= 0 {
                continue;
            }
            let start = (at - fade / 2).clamp(min, max - len);
            let (a, b) = (start.max(pos), (start + len).min(end));
            if a >= b {
                continue;
            }
            let n = (b - a) as usize;
            xs.resize(n, 0.0);
            ys.resize(n, 0.0);
            xs.fill(0.0);
            ys.fill(0.0);
            if let Some(i) = x {
                self.raw(i, a, &mut xs)?;
            }
            if let Some(i) = y {
                self.raw(i, a, &mut ys)?;
            }
            for j in 0..n {
                let u = ((a - start) as f64 + j as f64 + 0.5) / len as f64 * std::f64::consts::FRAC_PI_2;
                out[(a - pos) as usize + j] = (xs[j] as f64 * u.cos() + ys[j] as f64 * u.sin()) as f32;
            }
        }
        Ok(())
    }

    /// Where segment i plays, if it does. One that moved on from a file heard to its end plays from
    /// there, so that a gap between them is its own, and silent.
    fn playing(&self, i: usize) -> Option<Playing> {
        let heard = |s: &Segment| Some(s.plays()).filter(|(a, b)| s.w.is_none() && a < b);
        let s = &self.segments[i];
        let (a, b) = heard(s)?;
        let before = s.after.as_ref().filter(|_| a == s.at).and_then(|f| {
            let j = self.segments[..i].iter().rposition(|x| x.file == *f)?;
            Some((j, heard(&self.segments[j])?.1))
        });
        Some(match before {
            Some((j, end)) => Playing { i, a: a.min(end), b, after: Some(j) },
            None => Playing { i, a, b, after: None },
        })
    }

    /// Whether y carries straight on from x at `at`, as when a long recording is split into
    /// files at the size limit: no handle, starting where x's file ends. Those don't fade.
    fn carries_on(&self, x: Option<usize>, y: Option<usize>, at: i64) -> bool {
        let (Some(x), Some(y)) = (x, y) else { return false };
        let (x, y) = (&self.segments[x], &self.segments[y]);
        x.until.is_none() && x.at + x.frames == at && y.at == at && y.from == at
    }

    /// Segment i's own audio from take position pos into out: silence outside its file.
    fn raw(&mut self, i: usize, pos: i64, out: &mut [f32]) -> Result<(), Error> {
        let s = &mut self.segments[i];
        if s.r.is_none() {
            let path = self.dir.join(&s.file);
            s.r = Some(Reader::open(&path).map_err(|e| Error::io(&path, e))?);
        }
        let r = s.r.as_mut().unwrap();
        let skip = (s.at - pos).clamp(0, out.len() as i64) as usize;
        out[..skip].fill(0.0);
        r.read((pos - s.at).max(0), &mut out[skip..]);
        Ok(())
    }

    /// Saves a mark at pos. The caller keeps its own list; this only writes it down.
    pub fn add_mark(&mut self, pos: i64) -> Result<(), Error> {
        self.make_dir()?;
        self.write_mark(pos, &format!("mark  ({})", Local::now().time()))?;
        self.marks.push(pos);
        Ok(())
    }

    /// Removes the mark at pos, which the caller found in its own list: an `unmark` line is
    /// appended, so markers.txt keeps every mark ever made.
    pub fn remove_mark(&mut self, pos: i64) -> Result<(), Error> {
        self.make_dir()?;
        self.write_mark(pos, &format!("unmark  ({})", Local::now().time()))?;
        if let Some(i) = self.marks.iter().position(|&p| p == pos) {
            self.marks.remove(i);
        }
        Ok(())
    }

    /// The note on the mark at pos (`docs/screen.md`): appended to notes.txt; empty removes it.
    /// It's kept to one line, as [`rec_protocol::clean_note`] makes it.
    pub fn set_note(&mut self, pos: i64, note: &str) -> Result<(), Error> {
        let note = rec_protocol::clean_note(note);
        if self.notes.get(&pos).map_or(note.is_empty(), |n| *n == note) {
            return Ok(());
        }
        self.make_dir()?;
        let line =
            format!("{}  frame {pos}  ({})  note {note}", fmt_frames(pos, self.rate()), Local::now().time());
        append_lines(&self.dir.join(NOTES_NAME), &format!("{}\n", line.trim_end()), true, false)?;
        if note.is_empty() {
            self.notes.remove(&pos);
        } else {
            self.notes.insert(pos, note);
        }
        Ok(())
    }

    /// Appends a line to markers.txt. what starts with "mark" or "unmark".
    fn write_mark(&self, pos: i64, what: &str) -> Result<(), Error> {
        let line = format!("{}  frame {pos}  {what}\n", fmt_frames(pos, self.rate()));
        append_lines(&self.dir.join(MARKERS_NAME), &line, true, false)
    }

    /// Whether any of the take was placed by JACK's figures alone: the extra latency then (the
    /// latest such segment's), for the red `LAT` (`docs/kiosk.md`). Else, `≈` when some was
    /// placed by a check remembered, not made at that start of JACK: the amber `LAT≈`.
    pub fn lat(&self) -> Option<&str> {
        let jack = self.segments.iter().rev().find_map(|s| s.placed.strip_prefix("jack "));
        jack.or_else(|| self.segments.iter().any(|s| s.placed.starts_with("recalled ")).then_some("≈"))
    }

    /// Describes the take next to its audio, for people.
    fn write_info(&self) {
        let mut b = String::new();
        let rate = self.p.rate();
        let len = self.length();
        let _ = writeln!(b, "project   {}", name(&self.p.dir));
        let _ = writeln!(b, "take      {}", dir_name(self.id));
        let _ = writeln!(b, "length    {}  ({len} frames)", fmt_frames(len, rate));
        let _ = writeln!(b, "rate      {rate} Hz");
        // Each file's header has its own format; a take opened again later can hold files of an
        // earlier setting too.
        let _ = writeln!(b, "format    WAV, mono, {} (as recorded now)", crate::FORMAT);
        if !self.open.is_empty() {
            let _ = writeln!(b, "status    recording, or interrupted (the WAV headers are kept current)");
        }
        b.push_str("\nThe audio is as it was recorded: no latency compensation or offsets applied.\n");
        b.push_str(
            "Segments are listed oldest first. Where two of a track overlap, the later one plays.\n\n",
        );
        if let Some(lat) = self.lat().filter(|l| *l != "≈") {
            let _ = writeln!(
                b,
                "Not sample-accurate: segments placed by JACK's figures alone (its extra latency {lat}),\n\
                 with no loopback measured, are marked \"jack\" below; \"loopback\" ones were measured.\n"
            );
        }
        if self.segments.iter().any(|s| s.placed.starts_with("recalled ")) {
            b.push_str(
                "Close, not exact: segments marked \"recalled\" below were placed by a loopback check\n\
                 remembered from an earlier start of JACK on the same interface, rate and period.\n\n",
            );
        }
        let placed = self.segments.iter().any(|s| !s.placed.is_empty());
        let head = format!(
            "{:<30}  {:<24}  {:<12}  {:<12}  {:<19}  {}",
            "file",
            "input",
            "at",
            "length",
            "started",
            if placed { "placed" } else { "" }
        );
        let _ = writeln!(b, "{}", head.trim_end());
        for s in &self.segments {
            let input =
                self.p.tracks.iter().find(|t| t.number == s.track + 1).map_or("", |t| t.input.as_str());
            let started = s.started.map(|t| t.date_time()).unwrap_or_default();
            let line = format!(
                "{:<30}  {:<24}  {:<12}  {:<12}  {started:<19}  {}",
                s.file,
                input,
                fmt_frames(s.at, rate),
                fmt_frames(s.frames, rate),
                s.placed
            );
            let _ = writeln!(b, "{}", line.trim_end());
        }
        if !self.reverted.is_empty() {
            b.push_str("\nReverted: taken back after they were recorded. Still here, but never played or exported.\n");
            for f in &self.reverted {
                let _ = writeln!(b, "{f}");
            }
        }
        // Best effort: the index and the audio are what matter. info.txt is the one file that's
        // rewritten, since it's only a description.
        let _ = fs::write(self.dir.join(INFO_NAME), b);
    }
}

fn joined(errs: Vec<String>) -> Result<(), Error> {
    if errs.is_empty() { Ok(()) } else { Err(Error(errs.join("\n"))) }
}

/// A file that won't open, as the take reports it: "01-Vln_1.wav: not a WAV file".
fn read_problem(file: &str, e: io::Error) -> String {
    let msg = e.to_string();
    // The reader names the file already, for the errors it makes itself.
    let base = Path::new(file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if msg.starts_with(&format!("{base}: ")) { msg } else { format!("{file}: {msg}") }
}

/// `01-Vln_1.2.wav   track 1  at 4800  started 2026-09-25 11:21:00`, with `from 5200` after
/// `at` when the file has a handle before its punch-in.
pub(crate) fn parse_index_line(line: &str) -> Option<Segment> {
    let mut f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 5 || f[1] != "track" || f[3] != "at" || line.starts_with(char::is_whitespace) {
        return None;
    }
    let track: usize = f[2].parse().ok().filter(|&n| n >= 1)?;
    let at: i64 = f[4].parse().ok()?;
    let mut from = at;
    if f.get(5) == Some(&"from") {
        from = f.get(6)?.parse().ok()?;
        f.drain(5..7);
    }
    let started = match f.get(5..8) {
        Some(["started", d, t]) => Local::parse_date_time(&format!("{d} {t}")),
        _ => None,
    };
    let placed =
        f.iter().skip(5).position(|&w| w == "placed").map_or_else(String::new, |i| f[5 + i + 1..].join(" "));
    Some(Segment {
        track: track - 1,
        file: f[0].to_string(),
        at,
        frames: 0,
        from,
        until: None,
        started,
        placed,
        pass: 0,
        told: String::new(),
        punch: 0,
        after: None,
        w: None,
        r: None,
    })
}

/// `01-Vln_1.2.wav  until 9600`: where a file stops playing, at its punch-out.
pub(crate) fn parse_until_line(line: &str) -> Option<(String, i64)> {
    match line.split_whitespace().collect::<Vec<_>>()[..] {
        [file, "until", n] if !line.starts_with(char::is_whitespace) => {
            Some((file.to_string(), n.parse().ok()?))
        }
        _ => None,
    }
}

/// `01-Vln_1.2.wav  reverted  (12:00:00)`: a file taken back ([`Take::revert`]).
pub(crate) fn parse_reverted_line(line: &str) -> Option<String> {
    match line.split_whitespace().collect::<Vec<_>>()[..] {
        [file, "reverted", ..] if !line.starts_with(char::is_whitespace) => Some(file.to_string()),
        _ => None,
    }
}

/// A line of markers.txt that is a mark or removes one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Marker {
    Mark(i64),
    Unmark(i64),
}

/// `0:00:01.5  frame 72000  mark  (12:00:00)`, or `unmark` in place of `mark`.
pub(crate) fn parse_mark_line(line: &str) -> Option<Marker> {
    let word = |w: &str, name: &str| {
        w.strip_prefix(name).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    let f: Vec<&str> = line.split_whitespace().collect();
    f.windows(3).find_map(|w| {
        if w[0] != "frame" || !w[1].bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let pos = w[1].parse().ok()?;
        if word(w[2], "mark") {
            Some(Marker::Mark(pos))
        } else if word(w[2], "unmark") {
            Some(Marker::Unmark(pos))
        } else {
            None
        }
    })
}

/// `0:01:03.2  frame 3036000  (21:04:11)  note chorus 2`: the position and the note (empty:
/// removed).
pub(crate) fn parse_note_line(line: &str) -> Option<(i64, String)> {
    let rest = line.split_once("frame ")?.1;
    let (num, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let pos = num.parse().ok()?;
    let mut rest = rest.trim_start();
    if rest.starts_with('(') {
        rest = rest.split_once(')')?.1.trim_start();
    }
    let note = rest.strip_prefix("note")?;
    if !(note.is_empty() || note.starts_with(char::is_whitespace)) {
        return None;
    }
    Some((pos, note.trim().to_string()))
}

/// A position as `h:mm:ss.s`, truncated to a tenth of a second.
pub(crate) fn fmt_frames(frames: i64, rate: u32) -> String {
    let ns = (frames as f64 / rate as f64 * 1e9) as i64;
    let ns = ns - ns % 100_000_000;
    let (h, m) = (ns / 3_600_000_000_000, (ns / 60_000_000_000) % 60);
    let s = ns as f64 / 1e9 - ((ns / 60_000_000_000) * 60) as f64;
    format!("{h}:{m:02}:{s:04.1}")
}
