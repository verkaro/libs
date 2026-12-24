//! Text read strictly, for a file nobody is there to see a wrong guess in: a recipe (2026-12-24, the
//! family's `RFC-recipe.md`, section 6). [`Control::parse`] is the forgiving one, for a hand at a panel.

use core_resolve::one_slip;

use crate::{Control, Kind, Law, Shows, Unit, hz, normal, seconds, show_position, signed, trimmed};

/// How far past an end still counts as the end, as a part of it: what working the end out can lose.
const SLIP: f64 = 1e-9;

/// A figure as it's written.
#[derive(Clone, Copy)]
enum Got {
    /// The control's own number.
    Own(f64),
    /// What a dial sets.
    Means(f64),
}

impl Shows {
    /// Whether it's shown and read alone, the control's own number being no dial's face.
    pub(crate) fn alone(self) -> bool {
        !matches!(self, Shows::Seconds | Shows::Dbfs | Shows::Hz)
    }

    /// `x` as it's shown.
    pub(crate) fn text(self, x: f64) -> String {
        let steps = |one: &str, many: &str| {
            let n = trimmed(x, 3);
            let unit = if matches!(n.as_str(), "1" | "\u{2212}1") { one } else { many };
            format!("{n} {unit}")
        };
        match self {
            Shows::Seconds => seconds(x),
            Shows::Dbfs => signed(x, "dBFS"),
            Shows::Hz | Shows::Pitch | Shows::Rate => hz(x),
            Shows::Percent => format!("{} %", trimmed(x, 3)),
            Shows::Cents => steps("cent", "cents"),
            Shows::Semitones => steps("semitone", "semitones"),
            Shows::Octaves => steps("octave", "octaves"),
            Shows::Degrees => steps("degree", "degrees"),
        }
    }

    /// How many of it are an octave, for what's a step in pitch.
    fn an_octave(self) -> Option<f64> {
        match self {
            Shows::Cents => Some(1200.0),
            Shows::Semitones => Some(12.0),
            Shows::Octaves => Some(1.0),
            _ => None,
        }
    }

    /// `n` of `unit`, as what this shows. The unit is in lower case.
    pub(crate) fn of(self, n: Number, unit: &str) -> Option<f64> {
        let time = |n: Number| {
            Some(match unit {
                "us" | "\u{b5}s" | "\u{3bc}s" => n.times_ten_to(-6),
                "ms" => n.times_ten_to(-3),
                "s" => n.times_ten_to(0),
                "min" => 60.0 * n.times_ten_to(0),
                _ => return None,
            })
        };
        let hertz = |n: Number| match unit {
            "hz" => Some(n.times_ten_to(0)),
            "khz" => Some(n.times_ten_to(3)),
            _ => None,
        };
        let one = n.times_ten_to(0);
        match self {
            Shows::Seconds => time(n),
            Shows::Dbfs => (unit == "dbfs").then_some(one),
            Shows::Hz | Shows::Pitch => hertz(n),
            // As a tempo, or as the time once round takes.
            Shows::Rate if unit == "bpm" => Some(one / 60.0),
            Shows::Rate => hertz(n).or_else(|| time(n).filter(|t| *t > 0.0).map(|t| 1.0 / t)),
            Shows::Percent => (unit == "%").then_some(one),
            Shows::Cents | Shows::Semitones | Shows::Octaves => {
                let from = match unit {
                    "cent" | "cents" => 1200.0,
                    "semitone" | "semitones" => 12.0,
                    "octave" | "octaves" => 1.0,
                    _ => return None,
                };
                Some(one * self.an_octave()? / from)
            }
            Shows::Degrees => matches!(unit, "degree" | "degrees" | "\u{b0}").then_some(one),
        }
    }

    /// What it is, and the units to offer for a number that came without one.
    fn said(self) -> (&'static str, &'static [&'static str]) {
        match self {
            Shows::Seconds => ("a time", &["ms", "s"]),
            Shows::Dbfs => ("a level", &["dBFS"]),
            Shows::Hz => ("a frequency", &["Hz", "kHz"]),
            Shows::Pitch => ("a pitch, a note or a frequency", &["Hz"]),
            Shows::Rate => ("a rate, a tempo or the time once round takes", &["Hz", "bpm", "s"]),
            Shows::Percent => ("a percentage", &["%"]),
            Shows::Cents | Shows::Semitones | Shows::Octaves => {
                ("a step in pitch", &["cents", "semitones", "octaves"])
            }
            Shows::Degrees => ("an angle", &["degrees"]),
        }
    }
}

/// A plain number as it's written, so its unit can move the point without rounding twice.
#[derive(Clone, Copy)]
pub(crate) struct Number<'t> {
    under: bool,
    digits: &'t str,
}

impl<'t> Number<'t> {
    /// The number `t` starts with, and what's after it. A sign, digits and a point: no `e`.
    pub(crate) fn cut(t: &'t str) -> Option<(Number<'t>, &'t str)> {
        let bare = t.strip_prefix(['+', '-', '\u{2212}']).unwrap_or(t);
        let mut point = false;
        let more = |c: char| c.is_ascii_digit() || (c == '.' && !std::mem::replace(&mut point, true));
        let end = bare.len() - bare.trim_start_matches(more).len();
        let (digits, after) = bare.split_at(end);
        let some = digits.contains(|c: char| c.is_ascii_digit()) && !after.starts_with('.');
        some.then_some((Number { under: bare.len() < t.len() && !t.starts_with('+'), digits }, after))
    }

    /// Itself times ten to the `e`, rounded once: 2.3 kHz is 2,300 Hz.
    fn times_ten_to(self, e: i32) -> f64 {
        let v = format!("{}e{e}", self.digits).parse::<f64>().unwrap_or(f64::NAN);
        if self.under { -v } else { v }
    }
}

/// A note as a frequency: `A4` is 440 Hz, `C4` middle C, `C#3`, `Bb1`.
pub(crate) fn note(t: &str) -> Option<f64> {
    let mut rest = t.chars();
    let step = match rest.next()?.to_ascii_uppercase() {
        'C' => 0,
        'D' => 2,
        'E' => 4,
        'F' => 5,
        'G' => 7,
        'A' => 9,
        'B' => 11,
        _ => return None,
    };
    let rest = rest.as_str();
    let (bent, octave) = match rest.chars().next()? {
        '#' => (1, &rest[1..]),
        'b' => (-1, &rest[1..]),
        _ => (0, rest),
    };
    let digits = octave.strip_prefix('-').unwrap_or(octave);
    if digits.len() != 1 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let semitones = 12 * (octave.parse::<i32>().ok()? - 4) + step + bent - 9;
    Some(440.0 * libm::exp2(f64::from(semitones) / 12.0))
}

impl Control {
    /// Text to a value, for a file: as [`Control::parse`] reads, but nothing guessed.
    ///
    /// - **A unit has to be there** where there is one. A Q, a ratio and a plain number go without.
    /// - **The figure is taken as it's written,** never moved to a step.
    /// - **Out of range is refused,** and so is a switch's position by less than its whole name.
    /// - A dial's own number is said as one, `dial 3`, or as it's shown, `3 (234 us)`.
    ///
    /// The error is for a person, in ASCII, with `name` as the file has it: `grit.drive = 40 dB is over
    /// the most it goes, +30.0 dB`.
    pub fn read(&self, name: &str, text: &str) -> Result<f64, String> {
        let text = text.trim();
        let Kind::Value { lo, hi, unit, .. } = self.kind else {
            return self.read_whole(name, text);
        };
        let Some(got) = figure(unit, text) else {
            return Err(self.unread(name, text, unit));
        };
        let (v, x, ends) = match (got, unit) {
            (Got::Means(x), Unit::Dial(law)) => ((law.dial)(x), x, [(law.value)(lo), (law.value)(hi)]),
            (Got::Own(v) | Got::Means(v), _) => (v, v, [lo, hi]),
        };
        let low = if ends[0] <= ends[1] { 0 } else { 1 };
        let (least, most) = (ends[low], ends[1 - low]);
        let past = if x > most + SLIP * most.abs() {
            Some(("over the most", 1 - low))
        } else if x < least - SLIP * least.abs() || !v.is_finite() {
            Some(("under the least", low))
        } else {
            None
        };
        if let Some((which, end)) = past {
            let end = match (got, unit) {
                (Got::Means(_), Unit::Dial(law)) => law.shows.text(ends[end]),
                (_, Unit::Dial(_)) => format!("dial {}", ends[end]),
                _ => self.format(ends[end]),
            };
            return Err(ascii(&format!("{name} = {} is {which} it goes, {end}", short(text))));
        }
        let v = self.clamp(v);
        // `3 (234 us)` has to agree with itself.
        if text.contains('(') && normal(&fold(&self.format(v))) != normal(&fold(text)) {
            return Err(ascii(&format!("{name} = {} says two things: {}", short(text), self.format(v))));
        }
        Ok(v)
    }

    /// `v` in full, held to the range: text that [`Control::read`] takes back to the same bits. It's
    /// what's shown where that does; a file that keeps values uses this, not [`Control::format`].
    pub fn full(&self, v: f64) -> String {
        let v = self.clamp(v);
        let Kind::Value { unit, .. } = self.kind else {
            return self.format(v);
        };
        let law = match unit {
            Unit::Hz if v.abs() >= 1000.0 => return format!("{} kHz", moved(&format!("{v:e}"), -3)),
            Unit::Hz => return format!("{v} Hz"),
            Unit::Db => return format!("{}{v} dB", if v > 0.0 { "+" } else { "" }),
            Unit::Q => return format!("Q {v}"),
            Unit::Ratio => return format!("{v}:1"),
            Unit::Plain => return format!("{v}"),
            Unit::Dial(law) => law,
        };
        // The fewest figures that come back: 400 ms is kept as an octave of a second, and never is one.
        let own = format!("dial {v}");
        let x = (law.value)(v);
        let back = |t: &String| self.read("", t).is_ok_and(|b| b.to_bits() == v.to_bits());
        let said = (0..17).map(|d| law.shows.exactly(&format!("{x:.d$e}"))).find(back);
        said.filter(|s| s.len() <= own.len() || law.shows.alone()).unwrap_or(own)
    }

    /// Whether `v` is past `most`, what the unit can do at `rate` ([`Stage::most`](crate::Stage::most)):
    /// the words for it, if it is.
    pub fn within(&self, name: &str, v: f64, most: f64, rate: f64) -> Result<(), String> {
        if v <= most {
            return Ok(());
        }
        let (v, most) = (self.full(v), self.format(most));
        Err(ascii(&format!("{name} = {v} is over the most it goes at {}, {most}", hz(rate))))
    }

    /// A switch's position by its whole name, or as it's shown.
    fn read_whole(&self, name: &str, text: &str) -> Result<f64, String> {
        let Kind::Switch { positions, ratios } = self.kind else {
            return Err(format!("{name} isn't a switch"));
        };
        let t = text.to_lowercase();
        let is = |p: &&str| p.to_lowercase() == t || show_position(p, ratios).to_lowercase() == t;
        if let Some(i) = positions.iter().position(is) {
            return Ok(i as f64);
        }
        let near: Vec<&str> = positions
            .iter()
            .filter(|p| !t.is_empty() && (p.to_lowercase().starts_with(&t) || one_slip(p, &t)))
            .copied()
            .collect();
        let end = if near.is_empty() {
            format!(": it's {}", any(positions.iter().map(|p| show_position(p, ratios)).collect()))
        } else {
            format!(". Did you mean {}?", any(near.iter().map(|p| show_position(p, ratios)).collect()))
        };
        Err(ascii(&format!("no {} in {name}{end}", short(text))))
    }

    /// Whether the control's own number is one a person would know, a dial's, `3` of 1 to 7. A time kept
    /// in seconds, or in octaves of one, has nothing to read it from but what it means.
    fn has_a_face(&self, law: Law) -> bool {
        let Kind::Value { lo, hi, .. } = self.kind else {
            return false;
        };
        let all = |f: fn(f64) -> f64| {
            [lo, self.default, hi].iter().all(|&v| ((law.value)(v) - f(v)).abs() <= SLIP * f(v).abs())
        };
        !law.shows.alone() && !all(|v| v) && !all(libm::exp2)
    }

    /// Why a figure wasn't read, and what would be.
    fn unread(&self, name: &str, text: &str, unit: Unit) -> String {
        let (what, units): (&str, &[&str]) = match unit {
            Unit::Hz => Shows::Hz.said(),
            Unit::Db => ("a level in dB", &["dB"]),
            Unit::Q => ("a Q", &[]),
            Unit::Ratio => ("a ratio", &[]),
            Unit::Plain => ("a number with no unit", &[]),
            Unit::Dial(law) => law.shows.said(),
        };
        let shown = match unit {
            Unit::Dial(law) => law.shows.text((law.value)(self.default)),
            _ => self.format(self.default),
        };
        let offered = |t: String| self.read(name, &t).is_ok().then_some(t);
        if let Some((n, "")) = Number::cut(text) {
            let mut could: Vec<String> =
                units.iter().filter_map(|u| offered(format!("{text} {u}"))).collect();
            let own = n.times_ten_to(0);
            match unit {
                Unit::Dial(Law { shows: Shows::Percent, .. }) if own > 0.0 && own <= 1.0 => {
                    could.extend(offered(format!("{} %", trimmed(100.0 * own, 6))));
                }
                Unit::Dial(law) if self.has_a_face(law) => {
                    let means = law.shows.text((law.value)(own));
                    could.extend(offered(format!("dial {text}")).map(|t| format!("{t}, which is {means}")));
                }
                _ => {}
            }
            let could = if could.is_empty() { format!("as in {shown}") } else { any(could) };
            return ascii(&format!("{name} = {text} needs its unit: {could}"));
        }
        ascii(&format!("{name} = {} can't be read: it's {what}, as in {shown}", short(text)))
    }
}

/// What a control in this unit is told by `t`, if it's a figure for one.
fn figure(unit: Unit, t: &str) -> Option<Got> {
    let lower = t.to_lowercase();
    let t = lower.as_str();
    let cut = |t| Number::cut(t).map(|(n, rest)| (n, rest.trim_start()));
    let own = |t| cut(t).filter(|(_, rest)| rest.is_empty()).map(|(n, _)| Got::Own(n.times_ten_to(0)));
    match unit {
        Unit::Hz => cut(t).and_then(|(n, u)| Shows::Hz.of(n, u)).map(Got::Own),
        Unit::Db => cut(t).filter(|(_, u)| *u == "db").map(|(n, _)| Got::Own(n.times_ten_to(0))),
        Unit::Q => own(t.strip_prefix('q').unwrap_or(t).trim_start()),
        Unit::Ratio => own(t.strip_suffix(":1").unwrap_or(t).trim_end()),
        Unit::Plain => own(t),
        Unit::Dial(law) => {
            if let Some(face) = t.strip_prefix("dial ") {
                return own(face.trim_start());
            }
            if let (false, Some((face, means))) = (law.shows.alone(), t.split_once('(')) {
                return means.ends_with(')').then(|| own(face.trim_end())).flatten();
            }
            let of = cut(t).and_then(|(n, u)| law.shows.of(n, u));
            of.or_else(|| (law.shows == Shows::Pitch).then(|| note(t)).flatten()).map(Got::Means)
        }
    }
}

impl Shows {
    /// `sci`, a number as `{:e}` writes it, in the unit that suits its size and with every figure kept.
    fn exactly(self, sci: &str) -> String {
        let size: i32 = sci.split_once('e').and_then(|(_, e)| e.parse().ok()).unwrap_or(0);
        let (unit, shift) = match self {
            Shows::Seconds if size < -3 => ("us", 6),
            Shows::Seconds if size < 0 => ("ms", 3),
            Shows::Seconds => ("s", 0),
            Shows::Dbfs => ("dBFS", 0),
            Shows::Hz | Shows::Pitch | Shows::Rate if size >= 3 => ("kHz", -3),
            Shows::Hz | Shows::Pitch | Shows::Rate => ("Hz", 0),
            Shows::Percent => ("%", 0),
            Shows::Cents => ("cents", 0),
            Shows::Semitones => ("semitones", 0),
            Shows::Octaves => ("octaves", 0),
            Shows::Degrees => ("degrees", 0),
        };
        format!("{} {unit}", moved(sci, shift))
    }
}

/// `sci`, as `{:e}` writes a number, with its point moved `shift` places to the right, written plainly:
/// done on the digits, so none is lost.
fn moved(sci: &str, shift: i32) -> String {
    let (digits, e) = sci.split_once('e').unwrap_or((sci, "0"));
    let (sign, digits) = digits.strip_prefix('-').map_or(("", digits), |d| ("-", d));
    let (whole, part) = digits.split_once('.').unwrap_or((digits, ""));
    let digits = format!("{whole}{part}");
    let point = whole.len() as i32 + e.parse::<i32>().unwrap_or(0) + shift;
    let (whole, part) = if point <= 0 {
        ("0".to_string(), "0".repeat(-point as usize) + &digits)
    } else {
        let full = format!("{digits:0<n$}", n = point as usize);
        let (whole, part) = full.split_at(point as usize);
        (whole.trim_start_matches('0').to_string(), part.to_string())
    };
    let (whole, part) = (if whole.is_empty() { "0" } else { &whole }, part.trim_end_matches('0'));
    if part.is_empty() { format!("{sign}{whole}") } else { format!("{sign}{whole}.{part}") }
}

/// `a, b or c`.
fn any(mut of: Vec<String>) -> String {
    let last = of.pop().unwrap_or_default();
    if of.is_empty() { last } else { format!("{} or {last}", of.join(", ")) }
}

/// Text from a file, not said back past 40 letters.
fn short(text: &str) -> String {
    match text.char_indices().nth(40) {
        Some((i, _)) => format!("{}...", &text[..i]),
        None => text.to_string(),
    }
}

/// The letters that are written two ways, one way.
fn fold(text: &str) -> String {
    text.replace(['\u{b5}', '\u{3bc}'], "u").replace('\u{2212}', "-")
}

/// Fit for a terminal.
fn ascii(text: &str) -> String {
    fold(text).chars().map(|c| if c.is_ascii() && !c.is_ascii_control() { c } else { '?' }).collect()
}
