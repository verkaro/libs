//! An SFZ read: the text to [`Sfz`], and to [`Instrument`], its regions with the headers above
//! them resolved and the spec's defaults where nothing's said (`RFC-sfz-reader.md`; the drum
//! opcodes are belinda's, 2026-12-16). Opcodes outside the table are refused, with their line,
//! unless they're to be passed over. What a player can do with a region is the player's to say:
//! loops are read here, whether or not one plays them.
//!
//! Definitions from sfzformat.com's opcode pages, read 2026-12-16.

use std::fmt;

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

#[derive(Clone, Debug, PartialEq)]
pub struct Instrument {
    pub comments: Vec<String>,
    pub regions: Vec<Region>,
    /// What was left out, and its line.
    pub passed: Vec<(usize, String)>,
}

struct Head {
    line: usize,
    name: String,
    /// Line, name, value.
    opcodes: Vec<(usize, String, String)>,
}

fn unread(line: usize, what: impl Into<String>) -> Unread {
    Unread { line, what: what.into() }
}

/// The lines with their comments taken out, and the `//` comments.
fn uncomment(text: &str) -> Result<(Vec<String>, Vec<String>), Unread> {
    let (mut lines, mut comments) = (Vec::new(), Vec::new());
    let mut block = None;
    for (n, line) in text.lines().enumerate() {
        let mut kept = String::new();
        let mut rest = line;
        loop {
            if block.is_some() {
                let Some(at) = rest.find("*/") else { break };
                (rest, block) = (&rest[at + 2..], None);
                kept.push(' ');
                continue;
            }
            let slash = rest.find("//");
            // Only at a word's start, so a path may hold it.
            let star = rest
                .match_indices("/*")
                .map(|m| m.0)
                .find(|&i| rest[..i].chars().next_back().is_none_or(char::is_whitespace));
            match (slash, star) {
                (s, Some(b)) if s.is_none_or(|s| b < s) => {
                    kept.push_str(&rest[..b]);
                    (rest, block) = (&rest[b + 2..], Some(n + 1));
                }
                (Some(s), _) => {
                    kept.push_str(&rest[..s]);
                    let c = &rest[s + 2..];
                    comments.push(c.strip_prefix(' ').unwrap_or(c).to_string());
                    break;
                }
                _ => {
                    kept.push_str(rest);
                    break;
                }
            }
        }
        lines.push(kept);
    }
    match block {
        Some(line) => Err(unread(line, "a /* comment is never closed")),
        None => Ok((lines, comments)),
    }
}

/// Where each `name=` starts in a stretch of a line, and where its value does.
fn names(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_';
    (0..b.len())
        .filter(|&i| b[i] == b'=')
        .filter_map(|i| {
            let start = (0..i).rev().take_while(|&j| word(b[j])).last()?;
            (start == 0 || b[start - 1].is_ascii_whitespace()).then_some((start, i + 1))
        })
        .collect()
}

fn opcodes(s: &str, line: usize, head: Option<&mut Head>) -> Result<(), Unread> {
    let found = names(s);
    let before = s[..found.first().map_or(s.len(), |f| f.0)].trim();
    if !before.is_empty() {
        return Err(unread(line, format!("not understood: {before}")));
    }
    if found.is_empty() {
        return Ok(());
    }
    let head = head.ok_or_else(|| unread(line, "an opcode before any header"))?;
    for (i, &(start, value)) in found.iter().enumerate() {
        let name = &s[start..value - 1];
        let said = s[value..found.get(i + 1).map_or(s.len(), |f| f.0)].trim();
        if said.is_empty() {
            return Err(unread(line, format!("{name} has no value")));
        }
        // Only a path holds spaces.
        if !matches!(name, "sample" | "default_path") && said.contains(char::is_whitespace) {
            return Err(unread(line, format!("{name}: not understood: {said}")));
        }
        head.opcodes.push((line, name.into(), said.into()));
    }
    Ok(())
}

fn heads(text: &str) -> Result<(Vec<Head>, Vec<String>), Unread> {
    let (lines, comments) = uncomment(text.strip_prefix('\u{feff}').unwrap_or(text))?;
    let mut heads: Vec<Head> = Vec::new();
    for (n, line) in lines.iter().enumerate() {
        let n = n + 1;
        let first = line.trim_start();
        if first.starts_with('#') || line.contains('$') {
            return Err(unread(n, "#define, #include and $ variables aren't read"));
        }
        let mut rest = line.as_str();
        while let Some(open) = rest.find('<') {
            opcodes(&rest[..open], n, heads.last_mut())?;
            let close = rest[open..].find('>').ok_or_else(|| unread(n, "a header isn't closed"))? + open;
            let name = &rest[open + 1..close];
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_lowercase()) {
                return Err(unread(n, format!("not a header: <{name}>")));
            }
            heads.push(Head { line: n, name: name.into(), opcodes: Vec::new() });
            rest = &rest[close + 1..];
        }
        opcodes(rest, n, heads.last_mut())?;
    }
    Ok((heads, comments))
}

/// The text as written: `parse(x.to_text())` is `x`.
pub fn parse(text: &str) -> Result<Sfz, Unread> {
    let (heads, comments) = heads(text)?;
    let sections = heads
        .into_iter()
        .map(|h| Section { header: h.name, opcodes: h.opcodes.into_iter().map(|o| (o.1, o.2)).collect() })
        .collect();
    Ok(Sfz { comments, sections })
}

/// A key by number, or by name: `c4` is 60, `c#4` and `db4` 61.
pub(crate) fn key(s: &str) -> Option<u8> {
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
/// winning.
pub fn instrument(text: &str, unknown: Unknown) -> Result<Instrument, Unread> {
    let (heads, comments) = heads(text)?;
    let mut passed = Vec::new();
    let mut default_path = String::new();
    // Global, master, group: indices of the heads in force.
    let mut over: [Option<usize>; 3] = [None; 3];
    let mut regions = Vec::new();
    let pass = |line: usize, what: String, passed: &mut Vec<(usize, String)>| match unknown {
        Unknown::Refuse => Err(unread(line, format!("{what} isn't read"))),
        Unknown::PassOver => {
            passed.push((line, what));
            Ok(())
        }
    };
    for (i, head) in heads.iter().enumerate() {
        match head.name.as_str() {
            "control" => {
                for (line, name, v) in &head.opcodes {
                    if name == "default_path" {
                        default_path = v.replace('\\', "/");
                    } else {
                        pass(*line, name.clone(), &mut passed)?;
                    }
                }
            }
            "global" => over = [Some(i), None, None],
            "master" => (over[1], over[2]) = (Some(i), None),
            "group" => over[2] = Some(i),
            "region" => {
                let mut r = Region { line: head.line, ..Region::default() };
                for h in over.iter().flatten().chain([&i]) {
                    for (line, name, v) in &heads[*h].opcodes {
                        if !apply(&mut r, name, v).map_err(|e| unread(*line, e))? {
                            let entry = (*line, name.clone());
                            // Said once, however many regions are under it.
                            if unknown == Unknown::Refuse || !passed.contains(&entry) {
                                pass(*line, name.clone(), &mut passed)?;
                            }
                        }
                    }
                }
                if r.sample.is_empty() {
                    return Err(unread(head.line, "a region with no sample"));
                }
                r.sample = format!("{default_path}{}", r.sample);
                if r.lokey > r.hikey || r.lovel > r.hivel {
                    return Err(unread(head.line, "a region no note can reach: its low is over its high"));
                }
                if matches!((r.loop_start, r.loop_end), (Some(a), Some(b)) if b < a) {
                    return Err(unread(head.line, "loop_end is before loop_start"));
                }
                regions.push(r);
            }
            other => pass(head.line, format!("<{other}>"), &mut passed)?,
        }
    }
    Ok(Instrument { comments, regions, passed })
}
