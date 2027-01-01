//! A simulated backend for a recorder's deck (`rec-deck`'s [`Audio`]): a band plays into the inputs
//! all the time. Without a project, takes are held in memory as one peak level per track per block.
//! With one, the band is recorded into the project's takes as tones at the band's levels, and played
//! back from the files. Either way a whole deck runs, and is tested, without JACK.
//!
//! [`demo`] is the takes the conformance scripts expect an engine to start with (`rec-conformance`),
//! by length and marks; [`SimAudio::record_demo`] has the band's levels on them too.
//!
//! The band and the backend half of Dexter's `crates/sim`, moved in 2027-01-01 for vkro's recorder
//! (`VENDORED.md`). The engine round it, with the patch bay and the interface, is each recorder's own.

mod band;
#[cfg(test)]
mod tests;
mod trouble;

pub use band::{Band, SECTIONS, demo_track_names, kind_of, song_bars};

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use rec_deck::{Audio, SILENCE_DB, Source, Take};
use rec_engine::tracks::peak_db;
use rec_log::Log;
use rec_project::Project;
use rec_protocol::Health;
use rec_tape::{Passing, Tape};
use trouble::{Block, Trouble};

/// A simulated backend's settings. A 0 is its usual value, but for `seed`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Config {
    /// The track count without a project; a project has its own. Usually 32.
    pub tracks: usize,
    /// The sample rate without a project; a project sets its own. Usually 48000.
    pub rate: u32,
    /// Simulated blocks per second. Usually 100.
    pub block_rate: u32,
    /// Disk capacity without a project; a project uses its disk's. Usually 500 GB.
    pub disk_bytes: i64,
    pub seed: u64,
    /// The band's tempo. Usually 118, as the demo's takes are.
    pub bpm: f64,
}

/// `n` simulated physical inputs, for resolving a project's track list.
pub fn inputs(n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("sim:capture_{i}")).collect()
}

/// The band member playing into a simulated input: `sim:capture_N` is member N-1. Other ports
/// get the track's own number.
fn voice_of(input: &str, track: usize) -> usize {
    match input.strip_prefix("sim:capture_").and_then(|n| n.parse::<usize>().ok()) {
        Some(n) if n >= 1 => n - 1,
        _ => track,
    }
}

/// The demo's takes, by length and marks, as if a session had already happened: take 1 is one pass
/// of the song on up to 24 tracks with a mark per section, take 2 is a minute of tracks 1-8. Take 3
/// is empty. `block` is the frames in a block: a take is whole blocks long.
pub fn demo(tracks: usize, rate: u32, block: usize, band: &Band) -> Vec<Take> {
    let (rate, block) = (rate as f64, block as i64);
    let block_rate = rate / block as f64;
    let song_sec = song_bars() as f64 * band.bar_seconds();
    let n1 = ((song_sec + 2.0) * block_rate) as i64;
    let n2 = (60.0 * block_rate) as i64;
    let marks = band.section_starts().iter().map(|s| (s * rate) as i64).collect();
    let on = |k: usize| -> Vec<bool> { (0..tracks).map(|i| i < k).collect() };
    vec![
        Take { id: 1, length: n1 * block, marks, recorded: on(24), ..Take::default() },
        Take { id: 2, length: n2 * block, recorded: on(8), ..Take::default() },
        Take { id: 3, ..Take::default() },
    ]
}

const UNRECORDED: i8 = i8::MIN;

/// What was recorded in one take without a project: one peak level per track per block.
struct MemTape {
    peaks: Vec<Vec<i8>>,
}

impl MemTape {
    fn new(tracks: usize) -> MemTape {
        MemTape { peaks: vec![Vec::new(); tracks] }
    }

    fn read(&self, track: usize, block: i64) -> f64 {
        match usize::try_from(block).ok().and_then(|b| self.peaks[track].get(b)) {
            Some(&v) if v != UNRECORDED => v as f64,
            _ => SILENCE_DB,
        }
    }

    fn write(&mut self, track: usize, block: i64, db: f64) {
        let Ok(block) = usize::try_from(block) else { return };
        let p = &mut self.peaks[track];
        if p.len() < block {
            p.resize(block, UNRECORDED);
        }
        let v = db.clamp(-127.0, 3.0).round() as i8;
        if p.len() == block {
            p.push(v);
        } else {
            p[block] = v;
        }
    }
}

/// The simulated audio: a `Deck` is made on it, and advanced by [`SimAudio::block`].
pub struct SimAudio {
    tracks: usize,
    rate: f64,
    block_rate: u32,
    /// Frames per block.
    block: i64,
    band: Band,
    /// The band member playing into each track's input.
    voice: Vec<usize>,
    /// The performance clock: the band never stops playing.
    perf: f64,

    // Without a project.
    tapes: HashMap<u32, MemTape>,
    disk: i64,
    used: i64,

    // With one.
    files: Option<Files>,
    /// An auto punch-in's in- or out-point in the next block: the part of it to record.
    span: Option<(i64, i64)>,
    /// Winding: the take, and where the tape went from and to in the last block.
    wound: Option<(u32, i64, i64)>,
    /// The demo's trouble.
    trouble: Option<Trouble>,
}

struct Files {
    tape: Arc<Tape>,
    disk_free: Box<dyn Fn() -> u64 + Send>,
    bytes_per_track_second: i64,
    /// Tone phase per track, in cycles.
    phase: Vec<f64>,
    buf: Vec<f32>,
    /// The levels of the tape going by while the deck winds, and room for them.
    passing: Passing,
    passed: Vec<f32>,
}

impl Audio for SimAudio {
    fn process(&mut self, take: u32, pos: i64, frames: usize, src: &[Source], peaks: &mut [f64]) {
        self.perf += frames as f64 / self.rate;
        if self.files.is_some() {
            self.process_files(take, pos, frames, src, peaks);
            return;
        }
        self.span = None; // takes in memory keep whole blocks
        let wound = self.wound.take().filter(|w| w.0 == take);
        let fx = match &mut self.trouble {
            Some(t) => t.block(&Block {
                pos,
                rate: self.rate,
                tracks: self.tracks,
                playing: src.contains(&Source::Tape),
                recording: src.contains(&Source::Record),
            }),
            None => Default::default(),
        };
        let bpts = self.bytes_per_track_second();
        let tracks = self.tracks;
        let tk = self.tapes.entry(take).or_insert_with(|| MemTape::new(tracks));
        for (i, s) in src.iter().enumerate() {
            // An input driven hot: just under full scale, where the deck latches a clip.
            let input = if fx.hot == Some(i) { -0.05 } else { self.band.level(self.voice[i], self.perf) };
            peaks[i] = match s {
                Source::Record => {
                    tk.write(i, pos / self.block, input);
                    self.used += bpts * frames as i64 / self.rate as i64;
                    input
                }
                Source::Tape if fx.underrun => SILENCE_DB, // nothing to play
                Source::Tape => tk.read(i, pos / self.block),
                Source::Input => input,
                Source::Wind => wound.map_or(SILENCE_DB, |(_, a, b)| {
                    let blocks = a.min(b) / self.block..=a.max(b) / self.block;
                    blocks.map(|k| tk.read(i, k)).fold(SILENCE_DB, f64::max)
                }),
                Source::Silent => SILENCE_DB,
            };
        }
    }

    fn disk_free(&self) -> i64 {
        match &self.files {
            Some(f) => (f.disk_free)() as i64,
            None => self.disk - self.used,
        }
    }

    fn bytes_per_track_second(&self) -> i64 {
        match &self.files {
            Some(f) => f.bytes_per_track_second,
            None => self.rate as i64 * 3, // 24-bit mono WAV
        }
    }

    fn health(&self) -> Health {
        match &self.files {
            Some(f) => Health { write_error: f.tape.write_error(), ..Health::default() },
            None => self.trouble.as_ref().map(|t| t.health.clone()).unwrap_or_default(),
        }
    }

    fn record_span(&mut self, from: i64, until: i64) {
        self.span = Some((from, until));
    }

    fn wound(&mut self, take: u32, from: i64, to: i64) {
        self.wound = Some((take, from, to));
    }

    /// From the files, with a project; without one, each block's level held through the block.
    fn read_back(&mut self, take: u32, tracks: &[usize], pos: i64, frames: usize) -> Option<Vec<Vec<f32>>> {
        if let Some(f) = &self.files {
            return f.tape.read_back(take, tracks, pos, frames);
        }
        let tk = self.tapes.get(&take)?;
        let block = self.block.max(1);
        let amp = |i: usize, p: i64| 10f64.powf(tk.read(i, p / block) / 20.0) as f32;
        Some(tracks.iter().map(|&i| (0..frames as i64).map(|k| amp(i, pos + k)).collect()).collect())
    }
}

impl SimAudio {
    /// Takes in memory: track N hears the band's member N.
    pub fn new(cfg: &Config) -> SimAudio {
        let or = |v: u32, usual: u32| if v == 0 { usual } else { v };
        let (rate, block_rate) = (or(cfg.rate, 48000), or(cfg.block_rate, 100));
        let tracks = if cfg.tracks == 0 { 32 } else { cfg.tracks };
        SimAudio {
            tracks,
            rate: rate as f64,
            block_rate,
            block: (rate / block_rate) as i64,
            band: Band { bpm: if cfg.bpm > 0.0 { cfg.bpm } else { 118.0 }, seed: cfg.seed },
            voice: (0..tracks).collect(),
            perf: 0.0,
            tapes: HashMap::new(),
            disk: if cfg.disk_bytes > 0 { cfg.disk_bytes } else { 500_000_000_000 },
            used: 0,
            files: None,
            span: None,
            wound: None,
            trouble: None,
        }
    }

    /// Takes in the project's files, by its open `tape`: each track hears the band's member its
    /// input names (one of [`inputs`]).
    pub fn with_project(cfg: &Config, p: &Project, tape: &Arc<Tape>, log: Arc<Log>) -> SimAudio {
        let tracks = p.tracks().len();
        let mut a = SimAudio::new(&Config { tracks, rate: p.rate(), ..*cfg });
        a.voice = p.tracks().iter().enumerate().map(|(i, t)| voice_of(&t.input, i)).collect();
        a.files = Some(Files {
            tape: tape.clone(),
            disk_free: Box::new(p.disk_free_reader()),
            bytes_per_track_second: p.bytes_per_track_second() as i64,
            phase: vec![0.0; tracks],
            buf: Vec::new(),
            passing: Passing::new(tape, log),
            passed: vec![0.0; tracks],
        });
        a
    }

    /// With takes in memory: trouble now and then, on average this often, as a real deck runs into
    /// it (hot inputs, xruns, underruns while playing, dropped frames while recording), told in
    /// `log` as a real engine's is.
    pub fn with_trouble(mut self, every: Duration, log: Arc<Log>) -> SimAudio {
        let (every, blocks) = (every.as_secs_f64(), self.block_rate as f64);
        self.trouble = Some(Trouble::new(every, blocks, self.band.seed, log));
        self
    }

    pub fn tracks(&self) -> usize {
        self.tracks
    }

    pub fn rate(&self) -> u32 {
        self.rate as u32
    }

    /// Blocks a second.
    pub fn block_rate(&self) -> u32 {
        self.block_rate
    }

    /// The frames in a block: what the deck is advanced by.
    pub fn block(&self) -> usize {
        self.block as usize
    }

    fn process_files(&mut self, take: u32, pos: i64, frames: usize, src: &[Source], peaks: &mut [f64]) {
        let mut f = self.files.take().unwrap();
        f.buf.resize(frames, 0.0);
        // Only the span's part of the block is recorded (an auto punch-in's point, at its frame).
        let (from, until) = self.span.take().unwrap_or((pos, pos + frames as i64));
        let part = (from - pos) as usize..(until - pos) as usize;
        f.passed.fill(0.0);
        if !src.contains(&Source::Wind) {
            f.passing.rest();
        } else if let Some((take, a, b)) = self.wound.take() {
            f.passing.read(take, a, b, &mut f.passed);
        }
        for (i, &s) in src.iter().enumerate() {
            let mut v = SILENCE_DB;
            match s {
                Source::Record => {
                    v = self.band.level(self.voice[i], self.perf);
                    self.tone(&mut f, i, v);
                    f.tape.track(take, i, from, s, &f.buf[part.clone()], None);
                }
                Source::Tape => {
                    f.tape.track(take, i, pos, s, &[], Some(&mut f.buf));
                    v = peak_db(&f.buf);
                }
                Source::Input => {
                    v = self.band.level(self.voice[i], self.perf);
                    f.tape.track(take, i, pos, s, &[], None);
                }
                Source::Wind => {
                    f.tape.track(take, i, pos, s, &[], None);
                    v = peak_db(&f.passed[i..=i]);
                }
                Source::Silent => f.tape.track(take, i, pos, s, &[], None),
            }
            peaks[i] = v;
        }
        f.tape.sync();
        self.files = Some(f);
    }

    /// Fills the buffer with track's tone at level dBFS. Each track has its own pitch.
    fn tone(&self, f: &mut Files, track: usize, level: f64) {
        let amp = 10f64.powf(level / 20.0);
        let step = 110.0 * (self.voice[track] % 12 + 1) as f64 / self.rate;
        let mut ph = f.phase[track];
        for s in f.buf.iter_mut() {
            *s = (amp * (2.0 * std::f64::consts::PI * ph).sin()) as f32;
            ph += step;
        }
        f.phase[track] = ph - ph.floor();
    }

    /// Records the [`demo`]'s takes, the band playing on them, and gives them for the deck's
    /// `Config`. Only with takes in memory.
    pub fn record_demo(&mut self) -> Vec<Take> {
        let takes = demo(self.tracks, self.rate as u32, self.block as usize, &self.band);
        let block_rate = self.rate / self.block as f64;
        let mut written = 0;
        // Where in the song each was played: take 2 is from 30 s in.
        for (take, from) in takes.iter().zip([0.0, 30.0]) {
            let mut tape = MemTape::new(self.tracks);
            let blocks = take.length / self.block;
            for i in (0..self.tracks).filter(|&i| take.recorded[i]) {
                for b in 0..blocks {
                    tape.write(i, b, self.band.level(i, from + b as f64 / block_rate));
                }
                written += blocks;
            }
            self.tapes.insert(take.id, tape);
        }
        self.used = written * self.bytes_per_track_second() / block_rate as i64;
        takes
    }
}
