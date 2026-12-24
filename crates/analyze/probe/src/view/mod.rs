//! Any file looked at as on a scope, and given as numbers (assay's milestone 3, 2026-12-23): a stretch
//! of it from a time or a trigger ([`trace`]), one against another ([`xy`]), its [`spectrum`], its
//! [`bands`] every 10 ms, and what's left of one when another is taken from it ([`diff`]).
//!
//! Nothing here judges: a view has no verdict. Each is a [`View`]: JSON, a few lines in words, and
//! what a tool's front needs to draw it.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use analyze_bench::signal::{MARK_DB, MARK_GAP_SECS, MARK_SECS, mark};
use analyze_testkit::measure::{lateness, not_a_number, peak};
use core_units::gain_to_db;
use file_wav::Reader;
use serde_json::{Map, Value, json};

use crate::files::find_mark;

mod looks;

/// The pictures as data, for whoever draws a [`Drawing`].
pub use analyze_bench::picture::{Axis, Note, Picture, Scale, Series};
pub use analyze_testkit::measure::Window;
pub use looks::{POINTS, bands, diff, spectrum, trace, xy};

/// The most samples of one channel looked at together: 23 minutes at 48 kHz.
pub(crate) const MOST: u64 = 1 << 26;

/// One channel of a WAV, read a stretch at a time.
pub struct Sound {
    path: PathBuf,
    r: Reader,
    /// From 1.
    channel: u16,
}

impl Sound {
    /// `channel` counts from 1.
    pub fn open(path: impl AsRef<Path>, channel: u16) -> Result<Sound, String> {
        let path = path.as_ref().to_path_buf();
        let r = Reader::open_any(&path).map_err(|e| named(&path, &e))?;
        if !(1..=r.channels()).contains(&channel) {
            return Err(format!(
                "{}: it has {} channels, and no channel {channel}",
                path.display(),
                r.channels()
            ));
        }
        Ok(Sound { path, r, channel })
    }

    pub fn rate(&self) -> u32 {
        self.r.rate()
    }

    /// How many channels the file has.
    pub fn channels(&self) -> u16 {
        self.r.channels()
    }

    fn frames(&self) -> u64 {
        self.r.frames()
    }

    fn name(&self) -> String {
        self.path.display().to_string()
    }

    /// Up to `n` samples from `from`: fewer only at the file's end.
    fn read(&mut self, from: u64, n: u64) -> Result<Vec<f64>, String> {
        let n = n.min(self.frames().saturating_sub(from));
        if n > MOST {
            return Err(format!("{}: {n} samples are more than the {MOST} looked at together", self.name()));
        }
        let c = self.channel as usize - 1;
        // Those before it have to be read to get to it.
        let mut outs = vec![vec![]; c + 1];
        self.r.read_f64_at(from, n as usize, &mut outs).map_err(|e| named(&self.path, &e))?;
        Ok(outs.swap_remove(c))
    }

    /// [`Sound::read`], for what's worked out from every sample.
    fn numbers(&mut self, from: u64, n: u64) -> Result<Vec<f64>, String> {
        let x = self.read(from, n)?;
        match not_a_number(&x) {
            Some(k) => Err(format!("{}: sample {} isn't a number", self.name(), from + k as u64)),
            None => Ok(x),
        }
    }

    /// Where the sync mark starts, looked for as a run looks for it: from the file's start.
    fn mark(&mut self) -> Result<u64, String> {
        let rate = self.rate();
        let mark = mark(rate, MARK_DB);
        let x = self.numbers(0, head(rate) + mark.len() as u64)?;
        match find_mark(&x, &mark, rate) {
            Some(at) => Ok(at as u64),
            None => Err(format!("{}: no sync mark in its first {MARK_GAP_SECS} s", self.name())),
        }
    }

    fn json(&self) -> Value {
        json!({
            "path": self.name(),
            "rate": self.rate(),
            "channel": self.channel,
            "channels": self.channels(),
            "samples": self.frames(),
            "format": format(&self.r),
        })
    }
}

pub(crate) fn named(path: &Path, e: &io::Error) -> String {
    let said = e.to_string();
    // Some of the reader's own errors name the file already.
    if said.contains(&*path.to_string_lossy()) { said } else { format!("{}: {said}", path.display()) }
}

/// How a file's samples are stored, in words.
pub(crate) fn format(r: &Reader) -> String {
    format!("{}-bit{}", r.bits(), if r.is_float() { " float" } else { "" })
}

/// The mark and the silence after it, in samples.
fn head(rate: u32) -> u64 {
    [MARK_SECS, MARK_GAP_SECS].iter().map(|s| (s * rate as f64).round() as u64).sum()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Time {
    Secs(f64),
    Samples(u64),
}

impl Time {
    fn samples(self, rate: u32) -> u64 {
        match self {
            // A float too big for it stops at the most there is, and one under 0 at 0.
            Time::Secs(s) => (s * rate as f64).round() as u64,
            Time::Samples(n) => n,
        }
    }
}

/// What a stretch starts at, looked for from [`Span::from`] on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trigger {
    /// The first sample at or over a level, 1 being full scale, after one under it.
    Rising(f64),
    /// The first at or under a level after one over it.
    Falling(f64),
    /// The first sample, either way up, of more than a level.
    Above(f64),
    /// The sync mark's first sample.
    Mark,
}

/// Which stretch of a file.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Span {
    /// Where it starts, or where the trigger is looked for from: the file's start if it isn't said.
    pub from: Option<Time>,
    pub trigger: Option<Trigger>,
    /// How much before that to show as well.
    pub before: Option<Time>,
    /// How long, from the trigger on: to the file's end if it isn't said.
    pub len: Option<Time>,
}

/// A stretch found: samples of the first file.
struct Cut {
    from: u64,
    len: u64,
    found: Option<Value>,
}

impl Span {
    fn find(&self, s: &mut Sound) -> Result<Cut, String> {
        let (rate, frames) = (s.rate(), s.frames());
        let from = self.from.map_or(0, |t| t.samples(rate));
        if from >= frames {
            return Err(format!("{}: it ends at sample {frames}, before sample {from}", s.name()));
        }
        let (at, found) = match self.trigger {
            None => (from, None),
            Some(t) => {
                let at = t.find(s, from)?;
                let (what, level) = match t {
                    Trigger::Rising(l) => ("rising", Some(l)),
                    Trigger::Falling(l) => ("falling", Some(l)),
                    Trigger::Above(l) => ("above", Some(l)),
                    Trigger::Mark => ("mark", None),
                };
                let mut m = Map::from_iter([("on".to_string(), json!(what))]);
                m.extend(level.map(|l| ("level".to_string(), json!(l))));
                m.extend([("sample".to_string(), json!(at)), ("secs".into(), secs(at, rate))]);
                (at, Some(Value::Object(m)))
            }
        };
        let start = at - self.before.map_or(0, |t| t.samples(rate)).min(at);
        let end = self.len.map_or(frames, |t| at.saturating_add(t.samples(rate))).min(frames);
        if end <= start {
            return Err("a stretch of no samples has nothing to look at".into());
        }
        Ok(Cut { from: start, len: end - start, found })
    }
}

impl Trigger {
    fn find(self, s: &mut Sound, from: u64) -> Result<u64, String> {
        let met = |was: f64, v: f64| match self {
            Trigger::Rising(l) => was < l && v >= l,
            Trigger::Falling(l) => was > l && v <= l,
            Trigger::Above(l) => v.abs() > l,
            Trigger::Mark => false,
        };
        if self == Trigger::Mark {
            return match s.mark()? {
                at if at >= from => Ok(at),
                at => Err(format!("{}: the sync mark is at sample {at}, before sample {from}", s.name())),
            };
        }
        // Before the file there's silence.
        let mut was = if from == 0 { 0.0 } else { s.read(from - 1, 1)?[0] };
        let (mut at, mut lo, mut hi) = (from, f64::INFINITY, f64::NEG_INFINITY);
        while at < s.frames() {
            for v in s.read(at, 1 << 16)? {
                if met(was, v) {
                    return Ok(at);
                }
                (was, lo, hi, at) = (v, lo.min(v), hi.max(v), at + 1);
            }
        }
        let what = match self {
            Trigger::Rising(l) => format!("never rises through {l}"),
            Trigger::Falling(l) => format!("never falls through {l}"),
            _ => format!("is never over {}", self.level()),
        };
        Err(format!("{}: from sample {from} on it {what}: it goes from {lo:.6} to {hi:.6}", s.name()))
    }

    fn level(self) -> f64 {
        match self {
            Trigger::Rising(l) | Trigger::Falling(l) | Trigger::Above(l) => l,
            Trigger::Mark => f64::NAN,
        }
    }
}

/// How much later the second file is than the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Late {
    Samples(i64),
    /// By the sync mark in each.
    Mark,
    /// Where they fit over each other best.
    Match,
}

impl Late {
    /// In whole samples. A match is of the whole files.
    fn find(self, a: &mut Sound, b: &mut Sound) -> Result<i64, String> {
        match self {
            Late::Samples(n) => Ok(n),
            Late::Mark => Ok(b.mark()? as i64 - a.mark()? as i64),
            Late::Match => {
                let (x, y) = (a.numbers(0, u64::MAX)?, b.numbers(0, u64::MAX)?);
                lateness(&x, &y).ok_or_else(|| "one of them is silent, so there's no fit to find".into())
            }
        }
    }

    fn word(self) -> &'static str {
        match self {
            Late::Samples(_) => "said",
            Late::Mark => "mark",
            Late::Match => "match",
        }
    }
}

fn one_rate(a: &Sound, b: &Sound) -> Result<(), String> {
    if a.rate() == b.rate() {
        return Ok(());
    }
    Err(format!(
        "{} is at {} Hz and {} at {}: one rate, for one time base",
        a.name(),
        a.rate(),
        b.name(),
        b.rate()
    ))
}

/// What a view is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub enum Drawing {
    Lines(Vec<Picture>),
    /// Levels in bands, dBFS, a frame at a time, `edges` in Hz: one more than the bands.
    Bands {
        title: String,
        from_secs: f64,
        hop_secs: f64,
        edges: Vec<f64>,
        frames: Vec<Vec<f64>>,
    },
}

/// Something looked at.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    /// `trace`, `xy`, `spectrum`, `bands` or `diff`.
    pub kind: &'static str,
    /// What's found, by name, after the files and the stretch.
    pub found: Map<String, Value>,
    /// The most of it in words, a line each.
    pub says: Vec<String>,
    pub drawing: Drawing,
    /// What whoever asked has to add, after `engine`: a tool's version.
    pub also: Map<String, Value>,
}

impl View {
    /// `schema` 1: a field may be added, never renamed. A field a line, so a person can find their way
    /// and a long list of samples stays one line.
    pub fn to_json(&self) -> String {
        let mut all = Map::from_iter([
            ("schema".to_string(), json!(1)),
            ("engine".into(), json!(crate::ENGINE)),
            ("view".into(), json!(self.kind)),
        ]);
        all.extend(self.also.clone());
        all.extend(self.found.clone());
        let lines: Vec<String> = all.iter().map(|(k, v)| format!("  {}: {v}", json!(k))).collect();
        format!("{{\n{}\n}}\n", lines.join(",\n"))
    }

    /// Kept as a new file in `dir`, `stem-NNN.json`, never over one.
    pub fn write(&self, dir: impl AsRef<Path>, stem: &str) -> io::Result<PathBuf> {
        let (path, mut f) = core_keep::numbered(dir, stem, "json")?;
        f.write_all(self.to_json().as_bytes())?;
        f.sync_all()?;
        Ok(path)
    }
}

/// A number to nine figures: every step of 24 bits and of a 32-bit float told apart, and no longer than
/// that. What isn't a number is null.
fn num(v: f64) -> Value {
    json!(format!("{v:.8e}").parse::<f64>().ok().filter(|v| v.is_finite()))
}

fn nums(x: &[f64]) -> Value {
    x.iter().map(|v| num(*v)).collect()
}

/// A level in dB, to a millionth of one: null for nothing at all.
fn level(gain: f64) -> Value {
    json!(Some((gain_to_db(gain) * 1e6).round() / 1e6).filter(|v| v.is_finite()))
}

/// The same in words.
fn said(gain: f64) -> String {
    if gain > 0.0 { format!("{:.2}", gain_to_db(gain)) } else { "-inf".into() }
}

fn secs(sample: u64, rate: u32) -> Value {
    num(sample as f64 / rate as f64)
}

fn hz(v: f64) -> String {
    format!("{} Hz", (v * 1e3).round() / 1e3)
}

/// The fields every view starts with.
fn opening(files: &[&Sound], cut: &Cut) -> Map<String, Value> {
    let rate = files[0].rate();
    let mut span = Map::from_iter([
        ("from_sample".to_string(), json!(cut.from)),
        ("from_secs".into(), secs(cut.from, rate)),
        ("samples".into(), json!(cut.len)),
        ("secs".into(), secs(cut.len, rate)),
    ]);
    span.extend(cut.found.clone().map(|t| ("trigger".to_string(), t)));
    Map::from_iter([
        ("files".to_string(), files.iter().map(|s| s.json()).collect()),
        ("span".into(), Value::Object(span)),
    ])
}

fn silent(x: &[f64]) -> bool {
    peak(x) == 0.0
}

#[cfg(test)]
mod tests;
