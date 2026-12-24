//! A finished sound's spec: `[print]` where a process's has `[process]` and a rate, and what can be read
//! off a sound that's already made. Read as strictly.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::pack::{Checked, Pack, Packed, WHY, within};
use crate::spec::{Expect, apart, each_sound, first_schema, parsed, word};

/// The nearest starts may be to each other as `every_secs`: nearer, and over a third of the sound would be
/// at one, where a tick isn't counted.
const LEAST_EVERY_SECS: f64 = 0.05;

/// A spec with a `[print]`, `schema = 1`. The file it's for isn't in it: that's the command's.
#[derive(Clone, Debug, PartialEq)]
pub struct PrintPlan {
    pub name: String,
    pub print: Print,
    /// The pack's checks, those of the spec's in their places, and then the rest of the spec's.
    pub checks: Vec<PrintCheck>,
    pub pack: Option<Packed>,
}

/// `[print]`: what whoever made the sound knows of it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Print {
    /// Where a note or a strike begins on purpose: what stands out there isn't counted as a tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts: Option<Starts>,
    /// The sound that went in, a WAV by its path from the folder you're in: what `gain_against`,
    /// `band_against` and `length_against` are read against.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub against: Option<String>,
    /// How many samples later than that the print is, where they're too unlike to be laid over each other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_samples: Option<i64>,
    /// Said in the report, and used for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
}

/// `{ every_secs = 0.5, from_secs = 0.0 }`, or `{ at_secs = [0.0, 0.5] }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawStarts", into = "RawStarts")]
pub enum Starts {
    Every { every_secs: f64, from_secs: f64 },
    At(Vec<f64>),
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawStarts {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    every_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    from_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    at_secs: Option<Vec<f64>>,
}

impl TryFrom<RawStarts> for Starts {
    type Error = String;

    fn try_from(r: RawStarts) -> Result<Starts, String> {
        let time = |s: &f64| s.is_finite() && *s >= 0.0;
        match (r.every_secs, r.from_secs, r.at_secs) {
            (Some(every), from, None) => {
                let from_secs = from.unwrap_or(0.0);
                if !(every.is_finite() && every >= LEAST_EVERY_SECS) {
                    return Err(format!(
                        "starts every {every} s: it takes {LEAST_EVERY_SECS} or more, or most of the sound would \
                         be at one"
                    ));
                }
                if !time(&from_secs) {
                    return Err(format!("starts from {from_secs} s: 0 or later"));
                }
                Ok(Starts::Every { every_secs: every, from_secs })
            }
            (None, None, Some(at)) => match at.iter().find(|s| !time(s)) {
                _ if at.is_empty() => Err("at_secs has no starts in it: leave starts out".into()),
                Some(s) => Err(format!("a start at {s} s: 0 or later")),
                None => Ok(Starts::At(at)),
            },
            _ => Err("starts is { every_secs = 0.5, from_secs = 0 } or { at_secs = [0, 0.5] }".into()),
        }
    }
}

impl From<Starts> for RawStarts {
    fn from(s: Starts) -> RawStarts {
        match s {
            Starts::Every { every_secs, from_secs } => {
                RawStarts { every_secs: Some(every_secs), from_secs: Some(from_secs), at_secs: None }
            }
            Starts::At(at) => RawStarts { at_secs: Some(at), ..RawStarts::default() },
        }
    }
}

impl Starts {
    /// Each, in samples of a sound `len` long. One past its end is refused: the sound isn't what the spec
    /// was written for.
    pub(crate) fn samples(&self, len: usize, rate: u32) -> Result<Vec<usize>, String> {
        let r = rate as f64;
        let at = |s: f64| (s * r).round() as usize;
        let past = |s: f64| Err(format!("a start is said at {s} s, and it ends at {} s", len as f64 / r));
        match self {
            Starts::Every { from_secs, .. } if at(*from_secs) >= len => past(*from_secs),
            Starts::Every { every_secs, from_secs } => {
                Ok((0..).map(|k| at(from_secs + k as f64 * every_secs)).take_while(|s| *s < len).collect())
            }
            Starts::At(all) => match all.iter().find(|s| at(**s) >= len) {
                Some(s) => past(*s),
                None => Ok(all.iter().map(|s| at(*s)).collect()),
            },
        }
    }
}

/// One thing read off a finished sound, where, and what it should be. Without `channel` it's every
/// channel, and the worst is what's shown; without `from_secs` and `to_secs`, the whole of it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrintCheck {
    pub measure: PrintMeasure,
    /// From 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_secs: Option<f64>,
    /// How far it has fallen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high_hz: Option<f64>,
    /// What's no louder than this is a gap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under_dbfs: Option<f64>,
    /// And only if it's longer than this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_secs: Option<f64>,
    /// The size of tick there mustn't be room for: a part of what's expected, not of where.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub down_to_dbfs: Option<f64>,
    /// The size a tick has to be to count, where smaller ones are the sound's own: expected too, not where.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over_dbfs: Option<f64>,
    /// The other sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub expect: Expect,
    /// Why the expectation is what it is: printed in the report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// It's its spec's pack's, and not the spec's own.
    #[serde(skip)]
    pub from_pack: bool,
}

struct Info {
    unit: &'static str,
    /// The keys it can't do without.
    needs: &'static [&'static str],
    /// Those it can.
    takes: &'static [&'static str],
    accuracy: &'static str,
    about: &'static str,
}

macro_rules! measures {
    ($($name:ident $unit:literal [$($needs:literal)*] $takes:ident $accuracy:literal $about:literal;)*) => {
        /// What can be read off a finished sound. [`PrintMeasure::about`] says what each is. Some have the
        /// name of a [`Measure`](crate::Measure), which is of what comes out of a process.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
        #[serde(rename_all = "snake_case")]
        pub enum PrintMeasure { $(#[doc = $about] $name,)* }

        impl PrintMeasure {
            pub const ALL: &[PrintMeasure] = &[$(PrintMeasure::$name,)*];

            fn info(self) -> &'static Info {
                match self {
                    $(PrintMeasure::$name => &Info {
                        unit: $unit,
                        needs: &[$($needs),*],
                        takes: $takes,
                        accuracy: $accuracy,
                        about: $about,
                    },)*
                }
            }
        }
    };
}

const STRETCH: &[&str] = &["from_secs", "to_secs", "channel"];
const WHOLE: &[&str] = &["channel"];
const TICKS: &[&str] = &["over_dbfs", "from_secs", "to_secs", "channel"];
const ALL: &[&str] = &[];

measures! {
    Finite "" [] STRETCH "right each time"
        "Every sample is a number.";
    Peak "dBFS" [] STRETCH "0.001 dB"
        "The largest sample. Silence is -300, here and wherever a level is read.";
    TruePeak "dBTP" [] STRETCH "0.05 dB"
        "The largest between the samples too, read at four or five times the rate, twice at 96 kHz. The higher the tone the more of its top can fall between two readings: at 10 kHz it can read 0.12 dB low, at 20 kHz 0.47.";
    Loudness "LUFS" [] STRETCH "0.005 LU"
        "Integrated loudness, BS.1770-4, the channels summed, each weighted 1; or one channel's alone. Under 400 ms it's measured whole and ungated.";
    Dc "FS" [] STRETCH "1e-9 of full scale"
        "The mean.";
    Level "dBFS" [] STRETCH "0.001 dB"
        "The RMS, a full-scale sine's being 0.";
    Begins "dBFS" [] WHOLE "0.001 dB"
        "The first sample: over nothing much, the sound begins with a step up from silence. A note that starts at once is well up by the next few, so they aren't looked at; a jump after a silent first sample is a tick.";
    Ends "dBFS" [] WHOLE "0.001 dB"
        "The largest in the last 10 ms: over nothing much, the sound is cut off.";
    Length "s" [] ALL "0 s: a sample either way is seen"
        "How long it is.";
    FallsBy "s" ["by_db"] STRETCH "0.001 s"
        "When it's last over `by_db` dB under its loudest sample, from where the stretch starts.";
    Pitch "Hz" [] STRETCH "5 cents"
        "The pitch of a stretch, the middle one if it moves: 40 Hz to 5 kHz, and 50 ms of it at least. Invalid if it isn't clear.";
    Band "dBFS" ["low_hz" "high_hz"] STRETCH "0.1 dB"
        "The level between two frequencies, a sine's being its peak. It needs 53 ms, and a rate of 44.1, 48, 88.2 or 96 kHz; a tone within 50 Hz of either edge is partly on both sides of it.";
    Silences "gaps" ["under_dbfs" "over_secs"] STRETCH "the count exactly"
        "How many times nothing's over `under_dbfs` for longer than `over_secs`. The quiet before the first sound and after the last isn't a gap. A channel at a time, so what's only in the other is one.";
    Ticks "ticks" ["down_to_dbfs"] TICKS "the count exactly"
        "Clicks and steps in the wave: each millisecond that's 6 dB louder above 14 kHz than what's within 50 ms of it, and over -80 dBFS there; but not at one of [print]'s starts, 2 ms before to 15 after. Invalid if a step of `down_to_dbfs` could hide in over 1% of the sound, which bright sound makes it: `clear_to_dbfs` is the least that couldn't. With `over_dbfs`, for a sound whose own edges stand out, only what's as loud as a step of that is counted, and how many weren't is said. It needs a rate of 44.1 kHz or more.";
    StartTicks "dBFS" [] STRETCH "0.001 dB"
        "The loudest that stands out at one of [print]'s starts, as `ticks` finds it, by its level above 14 kHz: a step in the wave is about 15 dB bigger, a sample out of place 10. Its floor is what could be there unfound.";
    GainAgainst "dB" [] STRETCH "0.001 dB"
        "The level, RMS, against the sound that went in: `against`, in [print]. The two are laid over each other where they fit best, or by `late_samples`, and read where both are. A print of more channels than went in is held to the one, if it was one.";
    BandAgainst "dB" ["low_hz" "high_hz"] STRETCH "0.5 dB, on noise"
        "The level between two frequencies against what went in, laid over each other as for `gain_against`: a filter's curve, off any sound with something there. `band` says what it needs. Just under a steep slope it reads high, by 0.9 dB at 100 to 200 Hz on 24 dB an octave, and more under that. Invalid where what went in is over 80 dB under the rest of itself; and a print's band that far under the rest of it isn't known, only that it's no louder.";
    LengthAgainst "s" [] ALL "0 s: a sample either way is seen"
        "How much longer it is than what went in; under 0 if it's shorter.";
    SameAs "" ["file"] STRETCH "right each time"
        "The same samples as another file's, to the bit, at the same rate and in as many channels. What either file says about itself isn't looked at.";
}

impl<'de> Deserialize<'de> for PrintMeasure {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<PrintMeasure, D::Error> {
        let name = String::deserialize(d)?;
        PrintMeasure::named(&name).ok_or_else(|| {
            let what = match crate::Measure::named(&name) {
                Some(_) => "is read on what's played through a process, and a print is made already",
                None => "isn't a measure",
            };
            let can: Vec<String> = PrintMeasure::ALL.iter().map(|m| m.name()).collect();
            serde::de::Error::custom(format!("{name} {what}. For a print there's {}", can.join(", ")))
        })
    }
}

impl PrintMeasure {
    /// What it is, in words.
    pub fn about(self) -> &'static str {
        self.info().about
    }

    /// The unit it's in, and its expectation; empty for what's so or isn't.
    pub fn unit(self) -> &'static str {
        self.info().unit
    }

    /// Its name in a spec.
    pub fn name(self) -> String {
        word(self)
    }

    /// The one with that name.
    pub fn named(name: &str) -> Option<PrintMeasure> {
        PrintMeasure::ALL.iter().copied().find(|m| m.name() == name)
    }

    /// Whether it's read against the sound that went in, which [`Print::against`] names.
    pub fn is_against(self) -> bool {
        use PrintMeasure::*;
        matches!(self, GainAgainst | BandAgainst | LengthAgainst)
    }

    /// The keys a check of it has to have.
    pub fn needs(self) -> &'static [&'static str] {
        self.info().needs
    }

    /// The keys it can have, besides those, `expect` and `why`.
    pub fn takes(self) -> &'static [&'static str] {
        self.info().takes
    }

    /// How close to the truth the self-test holds it, on sounds whose answers are known.
    pub fn accuracy(self) -> &'static str {
        self.info().accuracy
    }
}

impl PrintCheck {
    /// The keys that were given, and what they say.
    fn given(&self) -> Vec<(&'static str, Value)> {
        [
            ("by_db", self.by_db.map(Value::from)),
            ("low_hz", self.low_hz.map(Value::from)),
            ("high_hz", self.high_hz.map(Value::from)),
            ("under_dbfs", self.under_dbfs.map(Value::from)),
            ("over_secs", self.over_secs.map(Value::from)),
            ("down_to_dbfs", self.down_to_dbfs.map(Value::from)),
            ("over_dbfs", self.over_dbfs.map(Value::from)),
            ("file", self.file.clone().map(Value::from)),
            ("from_secs", self.from_secs.map(Value::from)),
            ("to_secs", self.to_secs.map(Value::from)),
            ("channel", self.channel.map(Value::from)),
        ]
        .into_iter()
        .filter_map(|(k, v)| v.map(|v| (k, v)))
        .collect()
    }

    /// Where it's read, in words.
    pub(crate) fn place(&self) -> String {
        // A whole number as it was written: -50, and not -50.0.
        let said = |v: &Value| v.as_f64().map_or_else(|| v.to_string(), |n| n.to_string());
        let said: Vec<String> = self.given().iter().map(|(k, v)| format!("{k} {}", said(v))).collect();
        if said.is_empty() { String::new() } else { format!(" ({})", said.join(", ")) }
    }

    /// What's wrong with it, in words.
    pub(super) fn fault(&self, print: &Print) -> Result<(), String> {
        let (m, info, given) = (self.measure.name(), self.measure.info(), self.given());
        if let Some((k, _)) = given.iter().find(|(k, _)| !info.needs.contains(k) && !info.takes.contains(k)) {
            return Err(format!("{m} has no use for {k}"));
        }
        if let Some(k) = info.needs.iter().find(|k| !given.iter().any(|g| g.0 == **k)) {
            return Err(format!("{m} needs {k}"));
        }
        if matches!(self.expect, Expect::Curve(_)) {
            return Err(format!("{m} is one number, not a curve: a check for each place"));
        }
        self.expect.suits(&m, info.unit)?;
        if self.measure == PrintMeasure::StartTicks && print.starts.is_none() {
            return Err(format!("{m} needs to know where the starts are: starts, in [print]"));
        }
        if self.channel == Some(0) {
            return Err("channels are counted from 1".into());
        }
        // Not under what's allowed, and not over: so what isn't a number is refused as well.
        let within = |what: &str, v: Option<f64>, low: f64, high: f64| match v {
            Some(v) if !(v >= low && v <= high) => {
                Err(format!("{what} = {v} isn't between {low} and {high}"))
            }
            _ => Ok(()),
        };
        const DAY: f64 = 86_400.0;
        within("from_secs", self.from_secs, 0.0, DAY)?;
        within("to_secs", self.to_secs, 0.0, DAY)?;
        within("over_secs", self.over_secs, 0.0, DAY)?;
        within("by_db", self.by_db, 0.1, 300.0)?;
        within("under_dbfs", self.under_dbfs, -300.0, 0.0)?;
        // Over full scale too: under a hiss nothing smaller is sure to be found, and a spec can say so.
        within("down_to_dbfs", self.down_to_dbfs, -300.0, 40.0)?;
        within("over_dbfs", self.over_dbfs, -300.0, 40.0)?;
        if let (Some(over), Some(down)) = (self.over_dbfs, self.down_to_dbfs)
            && over > down
        {
            return Err(format!(
                "over_dbfs = {over} is over down_to_dbfs = {down}: it can't be sure of what it doesn't count"
            ));
        }
        within("low_hz", self.low_hz, 1.0, 192_000.0)?;
        within("high_hz", self.high_hz, 1.0, 192_000.0)?;
        for (low, high, what) in
            [(self.from_secs, self.to_secs, "from_secs"), (self.low_hz, self.high_hz, "low_hz")]
        {
            if let (Some(low), Some(high)) = (low, high)
                && low >= high
            {
                return Err(format!("{what} = {low} isn't under {high}, where it ends"));
            }
        }
        Ok(())
    }
}

impl Checked for PrintCheck {
    fn mark_from_pack(&mut self) {
        self.from_pack = true;
    }

    fn place(&self) -> PrintCheck {
        let expect = Expect::Holds(true);
        PrintCheck {
            expect,
            down_to_dbfs: None,
            over_dbfs: None,
            why: None,
            from_pack: false,
            ..self.clone()
        }
    }

    fn has_why(&self) -> bool {
        self.why.is_some()
    }

    fn within(&self, old: &PrintCheck) -> bool {
        let down = |c: &PrintCheck| c.down_to_dbfs.unwrap_or(0.0);
        let over = |c: &PrintCheck| c.over_dbfs.unwrap_or(f64::NEG_INFINITY);
        within(&self.expect, &old.expect) && down(self) <= down(old) && over(self) <= over(old)
    }

    fn held_to(&self) -> String {
        let down = self.down_to_dbfs.map(|d| format!(" down to {d} dBFS")).unwrap_or_default();
        let over = self.over_dbfs.map(|d| format!(" of over {d} dBFS")).unwrap_or_default();
        serde_json::to_string(&self.expect).expect("plain data") + &over + &down
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    schema: u32,
    name: String,
    pack: Option<String>,
    stated: Option<toml::Table>,
    print: Print,
    #[serde(default)]
    check: Vec<toml::Spanned<PrintCheck>>,
}

impl PrintPlan {
    /// A spec read. Refused, with the line, for a word it doesn't know, a key its measure has no use for,
    /// or anything that couldn't be read off a sound.
    pub fn from_toml(text: &str) -> Result<PrintPlan, String> {
        let top: toml::Table = parsed(text)?;
        let refuse = |why: &str| Err(why.to_string());
        match (top.contains_key("print"), top.contains_key("process")) {
            (true, true) => return refuse("it has a [print] and a [process]: one or the other"),
            (false, _) => {
                return refuse(
                    "it has no [print], so it's for a process: that's run, and a finished sound judged",
                );
            }
            _ => {}
        }
        if top.contains_key("rate") {
            return refuse("rate: a print's is its file's, so leave it out");
        }
        if top.contains_key("ceiling_dbfs") {
            return refuse("ceiling_dbfs is for what's played through a process, and nothing is here");
        }
        let w: Written = parsed(text)?;
        first_schema(w.schema)?;
        if let Some(late) = w.print.late_samples.filter(|l| l.unsigned_abs() > crate::view::MOST) {
            return refuse(&format!("late_samples = {late} is longer than any sound that's judged"));
        }
        let (lines, own) = apart(text, w.check);
        let line = |n: usize| lines.get(n).copied();
        let sound = |checks: &[PrintCheck], line: &dyn Fn(usize) -> Option<usize>| {
            each_sound(checks, line, |c| c.fault(&w.print))
        };
        let (checks, pack) = match w.pack {
            None if w.stated.is_some() => {
                return refuse("[stated] is for a pack, and there's none: pack = \"...\"");
            }
            None => {
                sound(&own, &line)?;
                (own, None)
            }
            Some(name) => {
                let pack = Pack::of(&name, true)?;
                // The spec's own first, as they're written, so what's wrong with one has its line.
                if !own.is_empty() {
                    sound(&own, &line)?;
                }
                let (checks, packed) = pack.with(&w.stated.unwrap_or_default(), own, WHY)?;
                sound(&checks, &|_| None)?;
                (checks, Some(packed))
            }
        };
        Ok(PrintPlan { name: w.name, print: w.print, checks, pack })
    }
}
