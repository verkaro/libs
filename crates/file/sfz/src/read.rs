//! An SFZ read: the text to [`Sfz`], and to [`Instrument`], its regions with the headers above
//! them resolved and the spec's defaults where nothing's said (`RFC-sfz-reader.md`; the drum
//! opcodes are belinda's, 2026-12-16). Opcodes outside the table are refused, with their line,
//! unless they're to be passed over. What a player can do with a region is the player's to say:
//! loops are read here, whether or not one plays them.
//!
//! Definitions from sfzformat.com's opcode pages, read 2026-12-16.

use std::collections::HashSet;
use std::path::Path;
use std::{fmt, io};

use crate::resolve::{At, Resolved, Settings, Source, as_path, resolve};
use crate::syntax::{Kind, Tree};
use crate::{Section, Sfz};

/// What won't read, and the line it's on, from 1.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unread {
    pub line: usize,
    pub what: String,
}

impl fmt::Display for Unread {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.what)
    }
}

impl std::error::Error for Unread {}

/// What's done with an opcode or a header that isn't known.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unknown {
    #[default]
    Refuse,
    /// Leave it out, and list it in [`Instrument::passed`].
    PassOver,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LoopMode {
    #[default]
    NoLoop,
    OneShot,
    Continuous,
    Sustain,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OffMode {
    /// At once.
    #[default]
    Fast,
    /// Through the release.
    Normal,
    /// Over `off_time`.
    Time,
}

/// A region, with everything that applies to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    /// The line its `<region>` is on.
    pub line: usize,
    /// As a path from the file's folder: `default_path` first, `\` read as `/`.
    pub sample: String,
    /// Its bytes, if they aren't UTF-8 and so `sample` only shows them: [`Region::path`] has whichever
    /// it is.
    pub sample_raw: Option<Vec<u8>>,
    pub lokey: u8,
    pub hikey: u8,
    pub pitch_keycenter: u8,
    /// Cents a key.
    pub pitch_keytrack: i32,
    /// Cents.
    pub tune: i32,
    /// Keys.
    pub transpose: i32,
    /// dB.
    pub volume: f64,
    /// -100 (left) to 100.
    pub pan: f64,
    /// Percent.
    pub amp_veltrack: f64,
    /// Points of the velocity curve, in order of velocity; empty for the usual one.
    pub amp_velcurve: Vec<(u8, f64)>,
    pub lovel: u8,
    pub hivel: u8,
    pub seq_length: u32,
    pub seq_position: u32,
    /// Plays when the note's random number is at least this...
    pub lorand: f64,
    /// ...and under this.
    pub hirand: f64,
    pub group: i64,
    /// The group whose regions, starting, cut this one.
    pub off_by: Option<i64>,
    pub off_mode: OffMode,
    /// Seconds.
    pub off_time: f64,
    /// Frames.
    pub offset: u64,
    /// The last frame played; `None` for the sample's last; -1 for no sound.
    pub end: Option<i64>,
    pub loop_mode: LoopMode,
    pub loop_start: Option<u64>,
    /// The last frame of the loop.
    pub loop_end: Option<u64>,
    /// Seconds.
    pub ampeg_attack: f64,
    pub ampeg_hold: f64,
    pub ampeg_decay: f64,
    /// Percent.
    pub ampeg_sustain: f64,
    pub ampeg_release: f64,
    /// Read and kept; what an output number means is the host's.
    pub output: u16,
}

impl Default for Region {
    fn default() -> Region {
        Region {
            line: 0,
            sample: String::new(),
            sample_raw: None,
            lokey: 0,
            hikey: 127,
            pitch_keycenter: 60,
            pitch_keytrack: 100,
            tune: 0,
            transpose: 0,
            volume: 0.0,
            pan: 0.0,
            amp_veltrack: 100.0,
            amp_velcurve: Vec::new(),
            lovel: 1,
            hivel: 127,
            seq_length: 1,
            seq_position: 1,
            lorand: 0.0,
            hirand: 1.0,
            group: 0,
            off_by: None,
            off_mode: OffMode::Fast,
            off_time: 0.006,
            offset: 0,
            end: None,
            loop_mode: LoopMode::NoLoop,
            loop_start: None,
            loop_end: None,
            ampeg_attack: 0.0,
            ampeg_hold: 0.0,
            ampeg_decay: 0.0,
            ampeg_sustain: 100.0,
            ampeg_release: 0.001,
            output: 0,
        }
    }
}

impl Region {
    /// The sample's path from the file's folder, to open it by.
    pub fn path(&self) -> &Path {
        as_path(self.sample_raw.as_deref().unwrap_or(self.sample.as_bytes()))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    pub comments: Vec<String>,
    pub regions: Vec<Region>,
    /// What was left out, and its line.
    pub passed: Vec<(usize, String)>,
}

fn unread(line: usize, what: impl Into<String>) -> Unread {
    Unread { line, what: what.into() }
}

/// A `//` comment as the writer was given it.
fn comments(tree: &Tree) -> Vec<String> {
    tree.nodes()
        .iter()
        .filter(|n| n.kind == Kind::LineComment)
        .map(|n| {
            let c = &tree.text(n.span)[2..];
            c.strip_prefix(' ').unwrap_or(c).to_string()
        })
        .collect()
}

/// The text as written: `parse(x.to_text())` is `x`. `#include`, `#define` and `$` are refused, since an
/// [`Sfz`] has no place for them: [`crate::syntax`] keeps them, and [`instrument`] follows them.
pub fn parse(text: &str) -> Result<Sfz, Unread> {
    let tree = Tree::new(text);
    let mut sections: Vec<Section> = Vec::new();
    for n in tree.nodes() {
        let line = tree.place(n.span.start).line;
        let own = |what: String| if what.contains('$') { Err(variable(line)) } else { Ok(what) };
        match n.kind {
            Kind::Bom | Kind::Space | Kind::Newline | Kind::LineComment | Kind::BlockComment => {}
            Kind::Define { .. } | Kind::Include { .. } | Kind::Variable => return Err(variable(line)),
            Kind::Error(p) => return Err(unread(line, p.to_string())),
            Kind::Header { name } => {
                let header = own(tree.text(name).into())?;
                if !header.bytes().all(|b| b.is_ascii_lowercase()) {
                    return Err(unread(line, format!("not a header: <{header}>")));
                }
                sections.push(Section { header, opcodes: Vec::new() });
            }
            Kind::Opcode { name, value } => {
                let (name, value) = (own(tree.text(name).into())?, own(tree.text(value).into())?);
                if value.is_empty() {
                    return Err(unread(line, format!("{name} has no value")));
                }
                let section = sections.last_mut().ok_or_else(|| unread(line, HEADLESS))?;
                section.opcodes.push((name, value));
            }
        }
    }
    Ok(Sfz { comments: comments(&tree), sections })
}

const HEADLESS: &str = "an opcode before any header";

fn variable(line: usize) -> Unread {
    unread(line, "#define, #include and $ variables aren't read here")
}

/// A key by number, or by name: `c4` is 60, `c#4` and `db4` 61. `None` for -1, which some opcodes take
/// for no key at all.
pub fn key(s: &str) -> Option<u8> {
    if let Ok(n) = s.parse::<u8>() {
        return (n <= 127).then_some(n);
    }
    let lower = s.to_ascii_lowercase();
    let mut chars = lower.chars();
    let step: i32 = match chars.next()? {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => return None,
    };
    let rest = chars.as_str();
    let (bend, octave) = match rest.strip_prefix('#') {
        Some(o) => (1, o),
        None => match rest.strip_prefix('b') {
            Some(o) => (-1, o),
            None => (0, rest),
        },
    };
    let n = (octave.parse::<i32>().ok()? + 1) * 12 + step + bend;
    u8::try_from(n).ok().filter(|n| *n <= 127)
}

/// Puts one opcode on a region. `Ok(false)` if it isn't one of the table's.
fn apply(r: &mut Region, name: &str, v: &str) -> Result<bool, String> {
    fn within<T: std::str::FromStr + PartialOrd + fmt::Display>(
        name: &str,
        v: &str,
        lo: T,
        hi: T,
    ) -> Result<T, String> {
        v.parse()
            .ok()
            .filter(|n| *n >= lo && *n <= hi)
            .ok_or_else(|| format!("{name} is {lo} to {hi}, not {v}"))
    }
    let note = || key(v).ok_or_else(|| format!("{name} is a key, 0 to 127 or a name like c4, not {v}"));
    let frames = u64::from(u32::MAX) + 1;
    match name {
        "sample" => r.sample = v.replace('\\', "/"),
        "key" => {
            let k = note()?;
            (r.lokey, r.hikey, r.pitch_keycenter) = (k, k, k);
        }
        "lokey" => r.lokey = note()?,
        "hikey" => r.hikey = note()?,
        "pitch_keycenter" => r.pitch_keycenter = note()?,
        "pitch_keytrack" => r.pitch_keytrack = within(name, v, -1200, 1200)?,
        "tune" => r.tune = within(name, v, -100, 100)?,
        "transpose" => r.transpose = within(name, v, -127, 127)?,
        "volume" => r.volume = within(name, v, -144.0, 6.0)?,
        "pan" => r.pan = within(name, v, -100.0, 100.0)?,
        "amp_veltrack" => r.amp_veltrack = within(name, v, -100.0, 100.0)?,
        "lovel" => r.lovel = within(name, v, 0, 127)?,
        "hivel" => r.hivel = within(name, v, 0, 127)?,
        "seq_length" => r.seq_length = within(name, v, 1, 100)?,
        // 0 is read as 1, as sfizz has it.
        "seq_position" => r.seq_position = within::<u32>(name, v, 0, 100)?.max(1),
        "lorand" => r.lorand = within(name, v, 0.0, 1.0)?,
        "hirand" => r.hirand = within(name, v, 0.0, 1.0)?,
        "group" => r.group = within(name, v, i64::from(i32::MIN), i64::from(u32::MAX))?,
        "off_by" => {
            let g = within(name, v, i64::from(i32::MIN), i64::from(u32::MAX))?;
            r.off_by = (g != 0).then_some(g);
        }
        "off_mode" => {
            r.off_mode = match v {
                "fast" => OffMode::Fast,
                "normal" => OffMode::Normal,
                "time" => OffMode::Time,
                _ => return Err(format!("off_mode is fast, normal or time, not {v}")),
            }
        }
        "off_time" => r.off_time = within(name, v, 0.0, 100.0)?,
        "offset" => r.offset = within(name, v, 0, frames)?,
        "end" => r.end = Some(within(name, v, -1, frames as i64)?),
        "loop_mode" => {
            r.loop_mode = match v {
                "no_loop" => LoopMode::NoLoop,
                "one_shot" => LoopMode::OneShot,
                "loop_continuous" => LoopMode::Continuous,
                "loop_sustain" => LoopMode::Sustain,
                _ => return Err(format!("loop_mode isn't {v}")),
            }
        }
        "loop_start" => r.loop_start = Some(within(name, v, 0, frames)?),
        "loop_end" => r.loop_end = Some(within(name, v, 0, frames)?),
        "ampeg_attack" => r.ampeg_attack = within(name, v, 0.0, 100.0)?,
        "ampeg_hold" => r.ampeg_hold = within(name, v, 0.0, 100.0)?,
        "ampeg_decay" => r.ampeg_decay = within(name, v, 0.0, 100.0)?,
        "ampeg_sustain" => r.ampeg_sustain = within(name, v, 0.0, 100.0)?,
        "ampeg_release" => r.ampeg_release = within(name, v, 0.0, 100.0)?,
        "output" => r.output = within(name, v, 0, 1024)?,
        "trigger" if v == "attack" => {}
        // A sample meant for the release, played on the hit, would be wrong: never passed over.
        "trigger" => return Err(format!("trigger={v}: only attack is read")),
        _ => {
            let Some(n) = name.strip_prefix("amp_velcurve_") else { return Ok(false) };
            let at: u8 = within(name, n, 0, 127)?;
            let level = within(name, v, 0.0, 1.0)?;
            match r.amp_velcurve.binary_search_by_key(&at, |p| p.0) {
                Ok(i) => r.amp_velcurve[i].1 = level,
                Err(i) => r.amp_velcurve.insert(i, (at, level)),
            }
        }
    }
    Ok(true)
}

/// The regions, each with what `<global>`, `<master>` and `<group>` above it say, the nearest
/// winning. For a text by itself: an `#include` is refused, and [`instrument_in`] follows it.
pub fn instrument(text: &str, unknown: Unknown) -> Result<Instrument, Unread> {
    let alone = |path: &str| match path {
        "" => Ok(text.as_bytes().to_vec()),
        _ => Err(io::Error::other("this was read as text, with no folder to look in")),
    };
    instrument_in("", &alone, unknown).map_err(|e| match e {
        Refused::Unread(e) => e,
        Refused::File(e) => unread(1, e.to_string()),
    })
}

/// Why a file isn't an instrument.
#[derive(Debug)]
pub enum Refused {
    /// It can't be read at all.
    File(io::Error),
    Unread(Unread),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::File(e) => e.fmt(f),
            Refused::Unread(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for Refused {}

/// The same of the file called `path` in `source`, with what it includes. A line is the first file's
/// unless another is named with it; a [`Region::line`] is its own file's, whichever that is.
pub fn instrument_in(path: &str, source: &impl Source, unknown: Unknown) -> Result<Instrument, Refused> {
    let resolved = resolve(path, source, Settings::default()).map_err(Refused::File)?;
    regions(&resolved, unknown).map_err(Refused::Unread)
}

fn regions(resolved: &Resolved, unknown: Unknown) -> Result<Instrument, Unread> {
    // Where something is: its line, and its file if that isn't the first.
    let place = |at: At, what: String| {
        let line = resolved.place(at).line;
        match at.paste {
            0 => (line, what),
            _ => (line, format!("{what} ({})", resolved.file(at).path)),
        }
    };
    let refuse = |at: At, what: String| {
        let (line, what) = place(at, what);
        unread(line, what)
    };
    if let Some(f) = resolved.faults().first() {
        return Err(refuse(f.at, f.problem.to_string()));
    }
    if let Some(o) = resolved.heads()[0].opcodes.first() {
        return Err(refuse(o.at, HEADLESS.into()));
    }
    let mut passed = Vec::new();
    // Said once, however many regions are under it, and however often its file is pasted.
    let (mut seen, mut listed) = (HashSet::new(), HashSet::new());
    let mut pass = |at: At, what: String| {
        if unknown == Unknown::Refuse {
            return Err(refuse(at, format!("{what} isn't read")));
        }
        if seen.insert((at.paste, at.span.start, what.clone())) {
            let entry = place(at, what);
            if listed.insert(entry.clone()) {
                passed.push(entry);
            }
        }
        Ok(())
    };
    let mut regions = resolved.regions().iter();
    let mut read = Vec::new();
    for head in &resolved.heads()[1..] {
        match head.name.as_deref().unwrap_or_default() {
            "control" => {
                for o in head.opcodes.iter().filter(|o| o.name != "default_path") {
                    pass(o.at, o.name.clone())?;
                }
            }
            "global" | "master" | "group" => {}
            "region" => {
                let region = regions.next().expect("one to each <region>");
                let mut r = Region { line: resolved.place(head.at).line, ..Region::default() };
                for o in resolved.opcodes(region) {
                    if o.value.is_empty() {
                        return Err(refuse(o.at, format!("{} has no value", o.name)));
                    }
                    match apply(&mut r, &o.name, &o.value) {
                        Ok(true) => {}
                        Ok(false) => pass(o.at, o.name.clone())?,
                        Err(e) => return Err(refuse(o.at, e)),
                    }
                }
                if r.sample.is_empty() {
                    return Err(refuse(head.at, "a region with no sample".into()));
                }
                let sample = resolved.sample_bytes(region).unwrap_or_default();
                r.sample = String::from_utf8_lossy(&sample).into_owned();
                r.sample_raw = std::str::from_utf8(&sample).is_err().then_some(sample);
                if r.lokey > r.hikey || r.lovel > r.hivel {
                    return Err(refuse(
                        head.at,
                        "a region no note can reach: its low is over its high".into(),
                    ));
                }
                if matches!((r.loop_start, r.loop_end), (Some(a), Some(b)) if b < a) {
                    return Err(refuse(head.at, "loop_end is before loop_start".into()));
                }
                read.push(r);
            }
            other => pass(head.at, format!("<{other}>"))?,
        }
    }
    Ok(Instrument { comments: comments(&resolved.files()[0].tree), regions: read, passed })
}
