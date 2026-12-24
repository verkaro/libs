//! The spec: what's measured, where, and what's expected. Written before the process is, and read
//! strictly.

use serde::{Deserialize, Serialize};

use crate::pack::{Pack, Packed, in_process_only};

/// A spec file, `schema = 1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: String,
    pub rate: u32,
    /// The loudest any probe is played, dBFS (the torture set apart): −1 unless the spec says.
    pub ceiling_dbfs: f64,
    pub process: Process,
    /// The pack's checks, those of the spec's in their places, and then the rest of the spec's.
    pub checks: Vec<Check>,
    pub pack: Option<Packed>,
}

/// `[process]`: what's measured, for a process that isn't a unit in a test. In-process only
/// `latency_samples` counts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Process {
    /// The program and its arguments, `{in}` and `{out}` in them for the files' paths. Not a shell's line.
    #[serde(default)]
    pub command: Vec<String>,
    /// Whether each file starts with the bench's sync mark. Off for what moves or stretches it, or rings
    /// on after it, and then `latency_samples` says how late.
    #[serde(default)]
    pub mark: Mark,
    #[serde(default)]
    pub latency_samples: Option<u32>,
    /// How many times as long as the sound it makes it, for one that stretches: 1 unless it says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    /// 1 for a program that only takes one channel: nothing in two is played.
    #[serde(default = "two")]
    pub channels: u16,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mark {
    #[default]
    On,
    Off,
}

fn two() -> u16 {
    2
}

impl Default for Process {
    fn default() -> Process {
        Process { command: vec![], mark: Mark::On, latency_samples: None, length: None, channels: two() }
    }
}

impl Process {
    fn fault(&self) -> Result<(), String> {
        if let Some(l) = self.length {
            if !(0.1..=10.0).contains(&l) {
                return Err(format!("[process]: length = {l} isn't between 0.1 and 10"));
            }
            if l != 1.0 && self.mark == Mark::On {
                return Err(
                    "[process]: a sync mark can't be found once it's stretched: mark = \"off\", and latency_samples"
                        .into()
                );
            }
        }
        for file in ["{in}", "{out}"] {
            if !self.command.is_empty() && !self.command.iter().skip(1).any(|a| a.contains(file)) {
                return Err(format!("[process]: the command's arguments need {file}, for the file's path"));
            }
        }
        match (self.mark, self.latency_samples) {
            (Mark::Off, None) => {
                Err("[process]: mark = \"off\" needs latency_samples, 0 if it isn't late".into())
            }
            (Mark::On, Some(_)) => {
                Err("[process]: latency_samples goes with mark = \"off\". With the mark on \
                 it's found: expect it with a latency check"
                    .into())
            }
            _ if !(1..=2).contains(&self.channels) => {
                Err(format!("[process]: channels = {} isn't 1 or 2", self.channels))
            }
            _ => Ok(()),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    schema: u32,
    name: String,
    rate: u32,
    ceiling_dbfs: Option<f64>,
    pack: Option<String>,
    stated: Option<toml::Table>,
    #[serde(default)]
    process: Process,
    #[serde(default)]
    check: Vec<toml::Spanned<Check>>,
}

fn minus_one() -> f64 {
    -1.0
}

/// One measure, where it's read, and what it should be. What's left out has the default
/// [`Measure::about`] gives; what the measure has no use for is refused.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub measure: Measure,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<Probe>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<Method>,
    /// The probe's peak, dBFS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_dbfs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_hz: Option<f64>,
    /// Which harmonic: 2 is the first over the fundamental.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harmonic: Option<usize>,
    /// The tone that's in, where `at_hz` is what's read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tone_hz: Option<f64>,
    /// Which repeat of an echo, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<usize>,
    /// Products over this aren't counted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below_hz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weighting: Option<Weighting>,
    /// How long a tone runs before it's read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settle_secs: Option<f64>,
    /// A burst's quiet level; its loud one is `at_dbfs`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_dbfs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub loud_secs: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiet_secs: Option<f64>,
    /// How long what moves is listened to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secs: Option<f64>,
    pub expect: Expect,
    /// Why the expectation is what it is: printed in the report.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    /// It's its spec's pack's, and not the spec's own.
    #[serde(skip)]
    pub from_pack: bool,
}

/// What a check expects, in the measure's own unit.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Raw", into = "Raw")]
pub enum Expect {
    /// `{ value = 3.0, tol = 0.1 }`, or `tol_pct = 5`; `db` for `value` where the unit is dB.
    Near { value: f64, tol: f64 },
    /// `{ range = [-30, -20] }`, `{ min = … }`, `{ max = … }`: an end that isn't there is infinite.
    Range { min: f64, max: f64 },
    /// `{ curve = [[20, 0.0], [1000, 3.0, 0.5]], tol = 0.1 }`: where, what, and a point's own
    /// tolerance if it has one.
    Curve(Vec<Point>),
    /// `{ holds = true }`: for what's so or isn't.
    Holds(bool),
    /// Nothing: only read, at each of these if there are any ([`Plan::reading`]). Not a spec's.
    Read(Vec<f64>),
}

/// A point of an expected curve.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Point {
    pub at: f64,
    pub value: f64,
    pub tol: f64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    db: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    value: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    range: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    max: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    curve: Option<Vec<Vec<f64>>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    holds: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tol: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tol_pct: Option<f64>,
}

impl Expect {
    /// Whether it's of the kind a measure is: `unit` is empty for what's so or isn't.
    pub(crate) fn suits(&self, m: &str, unit: &str) -> Result<(), String> {
        match (unit.is_empty(), self) {
            (_, Expect::Read(_)) | (true, Expect::Holds(_)) => Ok(()),
            (true, _) => Err(format!("{m} is so or isn't: expect = {{ holds = true }}")),
            (false, Expect::Holds(_)) => Err(format!("{m} is a number, in {unit}")),
            _ => Ok(()),
        }
    }

    /// The places it's read at, if it isn't only one.
    pub(crate) fn points(&self) -> Vec<Point> {
        match self {
            Expect::Curve(p) => p.clone(),
            Expect::Read(at) => at.iter().map(|&at| Point { at, value: 0.0, tol: f64::INFINITY }).collect(),
            _ => vec![],
        }
    }
}

impl TryFrom<Raw> for Expect {
    type Error = String;

    fn try_from(r: Raw) -> Result<Expect, String> {
        let given = [
            r.db.is_some(),
            r.value.is_some(),
            r.range.is_some(),
            r.min.is_some() || r.max.is_some(),
            r.curve.is_some(),
            r.holds.is_some(),
        ];
        if given.iter().filter(|g| **g).count() != 1 {
            return Err("expect one of: value (or db), range, min or max, curve, holds".into());
        }
        let numbers = [r.db, r.value, r.min, r.max, r.tol, r.tol_pct];
        let lists = r.range.iter().flatten().chain(r.curve.iter().flatten().flatten());
        if !numbers.iter().flatten().chain(lists).all(|v| v.is_finite()) {
            return Err("every number in expect must be finite".into());
        }
        if r.tol.is_some_and(|t| t < 0.0) || r.tol_pct.is_some_and(|t| t < 0.0) {
            return Err("a tolerance can't be under 0".into());
        }
        let tol = |value: f64| match (r.tol, r.tol_pct) {
            (Some(t), None) => Ok(t),
            (None, Some(p)) => Ok(value.abs() * p / 100.0),
            _ => Err("it needs a tol, or a tol_pct, and not both".to_string()),
        };
        if let Some(value) = r.db.or(r.value) {
            return Ok(Expect::Near { value, tol: tol(value)? });
        }
        if let Some(points) = &r.curve {
            if points.is_empty() {
                return Err("a curve needs a point".into());
            }
            let point = |p: &Vec<f64>| match p[..] {
                [at, value] => Ok(Point { at, value, tol: tol(value)? }),
                [at, value, own] if own >= 0.0 => Ok(Point { at, value, tol: own }),
                _ => Err("a curve's point is [where, what] or [where, what, tolerance]".to_string()),
            };
            return Ok(Expect::Curve(points.iter().map(point).collect::<Result<_, _>>()?));
        }
        if r.tol.is_some() || r.tol_pct.is_some() {
            return Err("a tolerance goes with a value or a curve".into());
        }
        if let Some(holds) = r.holds {
            return Ok(Expect::Holds(holds));
        }
        let [min, max] =
            r.range.unwrap_or([r.min.unwrap_or(f64::NEG_INFINITY), r.max.unwrap_or(f64::INFINITY)]);
        if min > max {
            return Err(format!("nothing is over {min} and under {max}"));
        }
        Ok(Expect::Range { min, max })
    }
}

impl From<Expect> for Raw {
    fn from(e: Expect) -> Raw {
        let raw = Raw::default();
        match e {
            Expect::Near { value, tol } => Raw { value: Some(value), tol: Some(tol), ..raw },
            Expect::Range { min, max } if min.is_finite() && max.is_finite() => {
                Raw { range: Some([min, max]), ..raw }
            }
            Expect::Range { min, max } => Raw {
                min: Some(min).filter(|v| v.is_finite()),
                max: Some(max).filter(|v| v.is_finite()),
                ..raw
            },
            Expect::Curve(p) => {
                Raw { curve: Some(p.iter().map(|p| vec![p.at, p.value, p.tol]).collect()), ..raw }
            }
            Expect::Holds(h) => Raw { holds: Some(h), ..raw },
            Expect::Read(_) => raw,
        }
    }
}

macro_rules! probes {
    ($($name:ident $about:literal;)*) => {
        /// What a process is played. [`Probe::about`] says what each is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub enum Probe { $(#[doc = $about] $name,)* }

        impl Probe {
            pub const ALL: &[Probe] = &[$(Probe::$name,)*];

            /// What it is, in words.
            pub fn about(self) -> &'static str {
                match self { $(Probe::$name => $about,)* }
            }
        }
    };
}

probes! {
    Impulse "One sample, then two seconds of silence, or `secs`, at -6 dBFS.";
    Sweep "Farina's, 20 Hz to 20 kHz (or 0.45 of the rate), two seconds, at -6 dBFS.";
    Tones "A whole-cycle tone, on a fresh process for each place it's read: `at_hz`, at `at_dbfs`, read over at least 0.2 s once it has run for `settle_secs`, 0.5 unless given.";
    LevelSteps "1 kHz, -80 dBFS up to the ceiling by 1 dB, its phase unbroken, each held for `settle_secs`, 0.1 unless given, and then read over 100 ms.";
    Bursts "A tone from a quiet level to a loud one and back, three times: `from_dbfs` to `at_dbfs`, for `quiet_secs` and `loud_secs`.";
    DcStep "The same with no tone: a constant.";
    Xy "A slow tone read from a crest, output against input: 20 Hz at the ceiling unless given.";
    TwinCcif "19 and 20 kHz, equal, together at `at_dbfs`.";
    TwinSmpte "60 Hz and 7 kHz, four to one, together at `at_dbfs`.";
    HighSines "Whole-cycle tones from 2 to 20 kHz at three levels, each where what folds can be told apart.";
    Carrier "A steady tone of a 48th of the rate, for what moves: `secs` of it, 8 unless given.";
    Noise "White, from a fixed seed.";
    Speech "A voice's shape made by code, in phrases, from a fixed seed.";
    Ess "A tone from a quiet level to a loud one and back, three times, as `bursts` is, under a steady 1 kHz at -20 dBFS: 6 kHz, -60 to -12 dBFS, unless given.";
    Sung "Harmonics of 55 Hz under one resonance, 300 Hz wide at 1 kHz.";
    Silence "Nothing.";
    Stereo "Noise in the left alone, the same in both, or one in each.";
    Rigs "The signals every unit's tests use: a torture set, silence, DC, noise and a -300 dBFS tail.";
}

impl Probe {
    /// Its name in a spec.
    pub fn name(self) -> String {
        word(self)
    }
}

/// How a response is read. Unsaid: by impulse if the process is linear and steady and no level is
/// named, else stepped.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    Impulse,
    Sweep,
    Stepped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Weighting {
    Flat,
    A,
}

/// What a curve's points, or a single reading, are placed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Axis {
    Dbfs,
    Hz,
    /// The input, full scale 1: only as a curve.
    Input,
    /// Which repeat, from 1: only as a curve.
    Repeat,
}

pub(crate) struct Info {
    pub unit: &'static str,
    pub probes: &'static [Probe],
    pub axis: Option<Axis>,
    /// The keys it reads, but for its axis's.
    keys: &'static [&'static str],
    about: &'static str,
}

macro_rules! measures {
    ($($name:ident $unit:literal [$($probe:ident)*] $axis:expr, [$($key:literal)*] $about:literal;)*) => {
        /// What can be measured. [`Measure::about`] says what each is.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        #[serde(rename_all = "snake_case")]
        pub enum Measure { $(#[doc = $about] $name,)* }

        impl Measure {
            pub const ALL: &[Measure] = &[$(Measure::$name,)*];

            pub(crate) fn info(self) -> &'static Info {
                match self {
                    $(Measure::$name => &Info {
                        unit: $unit,
                        probes: &[$(Probe::$probe),*],
                        axis: $axis,
                        keys: &[$($key),*],
                        about: $about,
                    },)*
                }
            }
        }
    };
}

use Axis::{Dbfs, Hz, Input, Repeat};

measures! {
    Gain "dB" [Tones LevelSteps] Some(Dbfs), ["at_hz" "settle_secs"]
        "The fundamental out against in, at `at_dbfs`. `at_hz` is 1000 unless given (tones).";
    Harmonic "dB" [Tones LevelSteps] Some(Dbfs), ["at_hz" "settle_secs" "harmonic"]
        "One harmonic against the fundamental that comes out.";
    Thd "dB" [Tones LevelSteps] Some(Dbfs), ["at_hz" "settle_secs"]
        "Every harmonic up to Nyquist together, against the fundamental that comes out.";
    ThdN "dB" [Tones LevelSteps] Some(Dbfs), ["at_hz" "settle_secs"]
        "All that isn't the fundamental or DC, to Nyquist, unweighted, against the fundamental.";
    EvenOdd "dB" [Tones LevelSteps] Some(Dbfs), ["at_hz" "settle_secs"]
        "The even harmonics together against the odd ones, the third up.";
    Dc "FS" [Tones LevelSteps] Some(Dbfs), ["at_hz" "settle_secs"]
        "The mean of what comes out while a tone goes in.";
    StaticCurve "dBFS" [LevelSteps] Some(Dbfs), ["settle_secs"]
        "The fundamental's level out for a level in: a compressor's curve.";
    Threshold "dBFS" [LevelSteps] None, ["settle_secs"]
        "Two lines and a quadratic join fitted to the static curve: where the lines meet.";
    Ratio ":1" [LevelSteps] None, ["settle_secs"]
        "The same fit: dB in for each dB out, over the knee.";
    Knee "dB" [LevelSteps] None, ["settle_secs"]
        "The same fit: the join's whole width.";
    Response "dB" [Impulse Sweep Tones] Some(Hz), ["at_dbfs" "method" "settle_secs"]
        "The gain at a frequency. Stepped tones are at `at_dbfs`, -20 unless given; a sweep is read on the third-octave centres from 40 Hz to 16 kHz, each the mean of a sixth of an octave.";
    Phase "deg" [Impulse Tones] Some(Hz), ["at_dbfs" "method" "settle_secs"]
        "The phase at a frequency, -180 to 180, the process's latency in it. Not read where the gain is under -60 dB.";
    GroupDelay "samples" [Impulse] Some(Hz), []
        "How the phase falls with frequency, there. Not read where the gain is under -60 dB.";
    Latency "samples" [Impulse] None, []
        "Where an impulse comes back largest; a fraction of a sample where the phase is a straight line.";
    Transfer "FS" [Xy] Some(Input), ["at_dbfs" "at_hz" "settle_secs"]
        "The output where the input passes a value, on a 20 Hz tone at the ceiling unless given.";
    Hysteresis "FS2" [Xy] None, ["at_dbfs" "at_hz" "settle_secs"]
        "The area of the loop the output draws against the input, a cycle: 0 for a curve with no memory.";
    Imd "dB" [TwinCcif TwinSmpte] None, ["at_dbfs" "at_hz" "settle_secs"]
        "The second and third order products of two tones, together, against the two tones together; or the one at `at_hz`.";
    Aliasing "dB" [HighSines] None, ["at_dbfs" "at_hz" "below_hz" "settle_secs"]
        "The largest product that isn't a harmonic, against its tone, the worst of all the tones: 2 to 20 kHz, at the ceiling, -12 and -24 dBFS unless given.";
    Attack "ms" [Bursts DcStep Ess] None, ["at_dbfs" "from_dbfs" "at_hz" "loud_secs" "quiet_secs"]
        "The time for 63% of the change in gain when the level goes up, the mean of three. From -30 to -6 dBFS, 0.5 s loud and 1 s quiet, 1 kHz unless given. On an ess it's the ess's gain, and nothing is told under 1 ms.";
    Release "ms" [Bursts DcStep Ess] None, ["at_dbfs" "from_dbfs" "at_hz" "loud_secs" "quiet_secs"]
        "The same when the level goes back down.";
    Overshoot "dB" [Bursts DcStep] None, ["at_dbfs" "from_dbfs" "at_hz" "loud_secs" "quiet_secs"]
        "How far the level out goes over where it settles, when the level goes up.";
    TremoloRate "Hz" [Carrier] None, ["at_dbfs" "secs"]
        "How often a tone's level goes up and down. Over 8 s at -20 dBFS unless given.";
    TremoloDepth "dB" [Carrier] None, ["at_dbfs" "secs"]
        "How far, lowest to highest.";
    VibratoRate "Hz" [Carrier] None, ["at_dbfs" "secs"]
        "How often a tone's pitch goes up and down, by its phase.";
    VibratoDepth "cents" [Carrier] None, ["at_dbfs" "secs"]
        "How far, lowest to highest.";
    Peak "dBFS" [Tones Noise Speech] Some(Dbfs), ["at_hz" "settle_secs"]
        "The largest sample out, once settled.";
    TruePeak "dBTP" [Tones Noise Speech] Some(Dbfs), ["at_hz" "settle_secs"]
        "The largest between the samples too.";
    Crest "dB" [Tones Noise Speech] Some(Dbfs), ["at_hz" "settle_secs"]
        "The peak over the RMS.";
    Loudness "LUFS" [Speech Noise Tones] Some(Dbfs), ["at_hz" "settle_secs"]
        "Integrated loudness, BS.1770-4.";
    SelfNoise "dBFS" [Silence] None, ["weighting"]
        "What comes out when nothing goes in: its RMS, a full-scale sine's being 0. Flat unless given.";
    Clicks "clicks" [Tones Silence] None, ["at_dbfs" "at_hz"]
        "Samples 20 dB over what's around them, for under a millisecond, and over -100 dBFS, in what comes out with the tone taken out of it; and, for a process that moves the tone, what stands out for a millisecond above 14 kHz. Invalid where a click as loud as what came out could be missed. The tone is 1 kHz at -20 dBFS unless given.";
    Crosstalk "dB" [Stereo] None, ["at_dbfs"]
        "With noise in the left alone, the right out against the left out.";
    Balance "dB" [Stereo] None, ["at_dbfs"]
        "With the same noise in both, the left out against the right out.";
    Side "dB" [Stereo] None, ["at_dbfs"]
        "With the same noise in both, what comes out different in the two, against what comes out the same: nothing, if mono in is mono out.";
    FoldDown "dB" [Stereo] None, ["at_dbfs"]
        "With a noise in each, the two channels summed to one: out against in.";
    Null "dB" [Stereo] None, ["at_dbfs"]
        "With a noise in each, what's left when what went in is taken from what came out, lined up by its latency, against what went in: nothing, if it changes nothing.";
    Product "dB" [Tones] Some(Hz), ["tone_hz" "at_dbfs" "settle_secs"]
        "The level at a frequency with a tone of `tone_hz` in, 1000 unless given, against the tone that went in: an image, or a ring modulator's sum. Read over a second, so both are whole Hz. At -20 dBFS unless given.";
    Bits "bits" [Tones] None, ["at_dbfs" "at_hz" "settle_secs"]
        "How finely it's rounded: everything that isn't the tone, taken for the error of even steps from -1 to 1. A 1 kHz tone at the ceiling unless given.";
    Chatter "turns" [Carrier] None, ["at_dbfs" "secs"]
        "How many times the gain on a steady tone turns round by over 1 dB, read every 4 ms: a gate that can't settle. Over 8 s at -20 dBFS unless given.";
    Loudest "dBTP" [Rigs] None, []
        "The largest true peak out of the torture set, silence, DC, full-scale noise and a -300 dBFS tail, whatever the ceiling: there are spikes to +24 dBFS in it.";
    RepeatTime "samples" [Impulse] Some(Repeat), ["secs"]
        "How long after an impulse a repeat's largest sample comes, the declared latency taken off. Repeats are counted from 1, over -90 dB, a millisecond's quiet between them. Heard for 4 s unless given.";
    RepeatLevel "dB" [Impulse] Some(Repeat), ["secs"]
        "A repeat's level against the impulse that went in, by its energy.";
    Darkening "dB" [Impulse] Some(Hz), ["repeat" "secs"]
        "The gain at a frequency from one repeat to the next: `repeat`, 2 unless given, against the one before it.";
    Tail "s" [Impulse] None, ["secs"]
        "How long after an impulse the last of it is 60 dB under its loudest sample. Heard for 4 s unless given.";
    Notches "notches" [Impulse] None, []
        "How many dips there are in the response, 20 Hz to 0.45 of the rate, each 10 dB under what's either side: a phaser's, with its sweep held still.";
    Wow "%" [Carrier] None, ["at_dbfs" "secs"]
        "How far a tone's speed wanders between 0.5 and 6 Hz: its RMS, unweighted. Over 8 s at -20 dBFS unless given.";
    Flutter "%" [Carrier] None, ["at_dbfs" "secs"]
        "The same between 6 and 100 Hz.";
    NoiseBand "dBFS" [Silence] Some(Hz), ["secs"]
        "What comes out when nothing goes in, in the third of an octave round a frequency, a full-scale sine's being 0. Heard for 8 s unless given.";
    Crackle "a second" [Silence] None, ["secs"]
        "How often there's a click when nothing goes in, as `clicks` counts them. Heard for 8 s unless given.";
    Shift "cents" [Tones] Some(Hz), ["at_dbfs" "settle_secs"]
        "How far a tone's pitch is moved: the loudest thing out against the tone in, over a second. At -20 dBFS unless given.";
    Formant "cents" [Sung] None, ["at_dbfs" "settle_secs"]
        "How far a resonance is moved, whatever the pitch does: the top of what the harmonics lie under, out against in.";
    Length "times" [Tones] None, ["at_dbfs" "settle_secs"]
        "How long a sound comes out against how long it went in. In-process it's always 1.";
    Finite "" [Rigs] None, []
        "Every sample out a number, on the torture set, silence, DC, noise and a -300 dBFS tail, one channel and two.";
    Linear "" [Noise] None, []
        "Twice the level in is twice the level out, and two sounds together are the two apart, a swept tone among them, within -100 dB, up to -6 dBFS.";
    TimeInvariant "" [Noise] None, []
        "The same later: a sound 331 samples late comes back 331 samples late, within -100 dB.";
    Deterministic "" [Noise] None, []
        "A second run on a fresh unit is the same to the bit; by files, within -140 dB.";
    Blocks "" [Rigs] None, []
        "The same to the bit in blocks of 1, 64 and 1,024.";
    Linked "" [Rigs] None, []
        "One detector for both channels: the reduction the same whichever the sound is in.";
}

/// `v` as serde spells it: `even_odd`, `level-steps`.
pub(crate) fn word(v: impl Serialize) -> String {
    match serde_json::to_value(v) {
        Ok(serde_json::Value::String(s)) => s,
        _ => unreachable!("a plain enum is a word"),
    }
}

impl Measure {
    /// What it is, in words, with its defaults.
    pub fn about(self) -> &'static str {
        self.info().about
    }

    /// The unit it's in, and its expectation.
    pub fn unit(self) -> &'static str {
        self.info().unit
    }

    /// What it can be read on, the first unless a check names another.
    pub fn probes(self) -> &'static [Probe] {
        self.info().probes
    }

    /// Its name in a spec.
    pub fn name(self) -> String {
        word(self)
    }

    /// The one with that name.
    pub fn named(name: &str) -> Option<Measure> {
        Measure::ALL.iter().copied().find(|m| m.name() == name)
    }

    /// The keys a check of it can have, besides `probe`, `expect` and `why`. The first is where a curve's
    /// points lie, if it can be a curve.
    pub fn keys(self) -> Vec<&'static str> {
        let axis = match self.info().axis {
            Some(Dbfs) => Some("at_dbfs"),
            Some(Hz) => Some("at_hz"),
            _ => None,
        };
        axis.into_iter().chain(self.info().keys.iter().copied()).collect()
    }

    /// How close to the truth the self-test holds it, on processes whose answers are known: a test keeps
    /// this to what it does. A real process's reading has the process in it.
    pub fn accuracy(self) -> &'static str {
        use Measure::*;
        match self {
            Gain | Harmonic | Thd | ThdN | Imd | Peak | Crest | SelfNoise | Product | RepeatLevel
            | NoiseBand => "0.001 dB",
            Response => "0.001 dB; by a sweep 0.1 dB",
            StaticCurve | Overshoot | Crosstalk | Balance | Side | FoldDown | Null | Darkening => "0.01 dB",
            EvenOdd | Aliasing | Threshold => "0.1 dB",
            TruePeak | Loudest => "0.05 dB",
            Bits => "0.05 bits",
            RepeatTime => "0 samples: it's a whole one",
            Tail => "0.001 s",
            Loudness => "0.005 LU",
            Knee => "0.5 dB",
            Ratio | Attack | Release => "1 %, or a sample if that's more",
            TremoloRate | VibratoRate | Wow | Flutter => "1 %",
            Shift => "0.1 cents",
            Formant => "20 cents",
            Length => "0 times: a sample either way is seen",
            TremoloDepth | VibratoDepth => "2 %",
            Phase => "0.01 degrees",
            GroupDelay => "0.1 samples",
            Latency => "0.01 samples; a whole number exactly",
            Dc => "1e-9 of full scale",
            Transfer => "1e-5 of full scale",
            Hysteresis => "under its floor, 1e-9, where there's none",
            Clicks | Chatter | Notches | Crackle => "the count exactly",
            Finite | Linear | TimeInvariant | Deterministic | Blocks | Linked => "right each time",
        }
    }

    /// Whether it's so or isn't, rather than a number.
    pub(crate) fn is_flag(self) -> bool {
        self.unit().is_empty()
    }
}

impl Check {
    /// What it measures and where, and nothing of what's expected.
    pub(crate) fn place(&self) -> Check {
        let expect = Expect::Holds(true);
        Check { probe: Some(self.on()), expect, why: None, from_pack: false, ..self.clone() }
    }

    /// The keys that were given.
    fn given(&self) -> Vec<&'static str> {
        [
            ("method", self.method.is_some()),
            ("at_dbfs", self.at_dbfs.is_some()),
            ("at_hz", self.at_hz.is_some()),
            ("harmonic", self.harmonic.is_some()),
            ("tone_hz", self.tone_hz.is_some()),
            ("repeat", self.repeat.is_some()),
            ("below_hz", self.below_hz.is_some()),
            ("weighting", self.weighting.is_some()),
            ("settle_secs", self.settle_secs.is_some()),
            ("from_dbfs", self.from_dbfs.is_some()),
            ("loud_secs", self.loud_secs.is_some()),
            ("quiet_secs", self.quiet_secs.is_some()),
            ("secs", self.secs.is_some()),
        ]
        .into_iter()
        .filter_map(|(k, on)| on.then_some(k))
        .collect()
    }

    /// The probe it's read on, but for a response's, which its method says.
    pub(crate) fn on(&self) -> Probe {
        self.probe.unwrap_or(self.measure.probes()[0])
    }

    /// What's wrong with it, in words.
    fn fault(&self, rate: u32, ceiling: f64) -> Result<(), String> {
        let (m, info) = (word(self.measure), self.measure.info());
        let refuse = |why: String| Err(why);
        if matches!(self.measure, Measure::Response | Measure::Phase | Measure::GroupDelay)
            && self.probe.is_some()
        {
            return refuse(format!("{m} is told how by `method`, not `probe`"));
        }
        if !info.probes.contains(&self.on()) {
            let can: Vec<String> = info.probes.iter().map(word).collect();
            return refuse(format!("{m} isn't read on {}, but on {}", word(self.on()), can.join(" or ")));
        }
        let axis = match info.axis {
            Some(Dbfs) => Some("at_dbfs"),
            Some(Hz) => Some("at_hz"),
            _ => None,
        };
        if let Some(k) = self.given().into_iter().find(|k| !info.keys.contains(k) && Some(*k) != axis) {
            return refuse(format!("{m} has no use for {k}"));
        }
        if self.on() == Probe::LevelSteps && self.at_hz.is_some() {
            return refuse("level-steps are at 1 kHz: for at_hz, probe = \"tones\"".into());
        }
        let points: Vec<Point> = self.expect.points();
        match (info.axis, points.is_empty()) {
            (None, false) => return refuse(format!("{m} is one number, not a curve")),
            (Some(Input | Repeat), true) => return refuse(format!("{m} is expected as a curve")),
            (Some(_), false) if axis.is_some_and(|a| self.given().contains(&a)) => {
                return refuse(format!("a curve's points say where: leave out {}", axis.unwrap_or_default()));
            }
            (Some(Dbfs), true) if self.at_dbfs.is_none() => return refuse(format!("{m} needs at_dbfs")),
            (Some(Hz), true) if self.at_hz.is_none() => return refuse(format!("{m} needs at_hz")),
            _ => {}
        }
        self.expect.suits(&m, info.unit)?;
        if self.measure == Measure::Harmonic && self.harmonic.is_none_or(|h| h < 2) {
            return refuse("it needs harmonic = 2 or more".into());
        }
        if self.repeat.is_some_and(|n| n < 2) {
            return refuse("repeat is held against the one before: 2 or more".into());
        }
        if self.measure == Measure::Phase && self.method == Some(Method::Sweep) {
            return refuse("a sweep gives no phase here: impulse or stepped".into());
        }
        // Everywhere it's read, and every time and level it names.
        let mut hz: Vec<f64> =
            self.at_hz.iter().chain(&self.tone_hz).chain(&self.below_hz).copied().collect();
        let mut dbfs: Vec<f64> = self.at_dbfs.iter().chain(&self.from_dbfs).copied().collect();
        match info.axis {
            Some(Hz) => hz.extend(points.iter().map(|p| p.at)),
            Some(Dbfs) => dbfs.extend(points.iter().map(|p| p.at)),
            Some(Input) => {
                let top = core_units::db_to_gain(self.at_dbfs.unwrap_or(ceiling));
                if let Some(p) = points.iter().find(|p| p.at.abs() >= top) {
                    return refuse(format!("an input of {} isn't inside the probe's ±{top:.3}", p.at));
                }
            }
            Some(Repeat) => {
                if let Some(p) = points.iter().find(|p| p.at < 1.0 || p.at.fract() != 0.0) {
                    return refuse(format!("repeats are counted 1, 2, 3, and not {}", p.at));
                }
            }
            None => {}
        }
        if let Some(f) = hz.iter().find(|f| !(**f > 0.0 && **f < rate as f64 / 2.0)) {
            return refuse(format!("{f} Hz isn't between 0 and half the rate"));
        }
        if let Some(d) = dbfs.iter().find(|d| !(**d >= -300.0 && **d <= ceiling)) {
            return refuse(format!("{d} dBFS isn't between -300 and the ceiling, {ceiling} (ceiling_dbfs)"));
        }
        if self.on() == Probe::LevelSteps
            && let Some(d) = dbfs.iter().find(|d| d.fract() != 0.0 || **d < -80.0)
        {
            return refuse(format!("level-steps are whole dB from -80 up, not {d}: or probe = \"tones\""));
        }
        let secs = [self.settle_secs, self.loud_secs, self.quiet_secs, self.secs];
        if let Some(s) = secs.iter().flatten().find(|s| !(**s >= 0.02 && **s <= 600.0)) {
            return refuse(format!("{s} s isn't between 0.02 and 600"));
        }
        Ok(())
    }
}

/// A spec's text as what it should be: in words, with the line, why it isn't.
pub(crate) fn parsed<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, String> {
    toml::from_str(text).map_err(|e| e.to_string().trim_end().to_string())
}

pub(crate) fn first_schema(schema: u32) -> Result<(), String> {
    if schema == 1 { Ok(()) } else { Err(format!("schema {schema} isn't one this reads: 1 is")) }
}

/// Checks, and the line each was written on.
pub(crate) fn apart<C>(text: &str, checks: Vec<toml::Spanned<C>>) -> (Vec<usize>, Vec<C>) {
    let line = |c: &toml::Spanned<C>| 1 + text[..c.span().start].matches('\n').count();
    (checks.iter().map(line).collect(), checks.into_iter().map(toml::Spanned::into_inner).collect())
}

/// Each check held to `fault`; the first that has one, by its number and `line`, where it was written.
pub(crate) fn each_sound<C>(
    checks: &[C],
    line: impl Fn(usize) -> Option<usize>,
    fault: impl Fn(&C) -> Result<(), String>,
) -> Result<(), String> {
    if checks.is_empty() {
        return Err("it has no checks".into());
    }
    for (n, c) in checks.iter().enumerate() {
        let line = line(n).map(|l| format!(" at line {l}")).unwrap_or_default();
        fault(c).map_err(|why| format!("check {}{line}: {why}", n + 1))?;
    }
    Ok(())
}

impl Plan {
    /// Measures only read, with nothing expected of them: a level's every dB, a frequency's every third
    /// of an octave, or the one number. The verdict is `read`, or invalid.
    pub fn reading(rate: u32, what: &[Measure]) -> Result<Plan, String> {
        let ceiling = minus_one();
        let mut checks = vec![];
        for &measure in what {
            let info = measure.info();
            let steps = info.probes.contains(&Probe::LevelSteps);
            let at = match info.axis {
                Some(Dbfs) if steps => (-80..=ceiling as i32).map(f64::from).collect(),
                Some(Hz) => {
                    let under = |f: &f64| *f < 0.5 * rate as f64;
                    analyze_testkit::signal::THIRDS.into_iter().filter(under).collect()
                }
                Some(Input) => (-8..=8).map(|k| k as f64 / 10.0).collect(),
                Some(Repeat) => vec![1.0, 2.0, 3.0],
                _ => vec![],
            };
            let harmonics = if measure == Measure::Harmonic { 2..=5 } else { 0..=0 };
            for harmonic in harmonics {
                checks.push(Check {
                    measure,
                    probe: steps.then_some(Probe::LevelSteps),
                    method: None,
                    at_dbfs: (info.axis == Some(Dbfs) && !steps).then_some(-20.0),
                    at_hz: None,
                    harmonic: Some(harmonic).filter(|h| *h > 0),
                    tone_hz: None,
                    repeat: None,
                    below_hz: None,
                    weighting: None,
                    settle_secs: None,
                    from_dbfs: None,
                    loud_secs: None,
                    quiet_secs: None,
                    secs: None,
                    expect: Expect::Read(at.clone()),
                    why: None,
                    from_pack: false,
                });
            }
        }
        let name = "a reading, nothing expected".into();
        Plan { name, rate, ceiling_dbfs: ceiling, process: Process::default(), checks, pack: None }
            .sound(|_| None)
    }

    /// Whether it could be measured. `line` is where a check was written.
    fn sound(self, line: impl Fn(usize) -> Option<usize>) -> Result<Plan, String> {
        if !(8000..=384_000).contains(&self.rate) {
            return Err(format!("a rate of {} isn't between 8000 and 384000", self.rate));
        }
        if !(self.ceiling_dbfs >= -60.0 && self.ceiling_dbfs <= 0.0) {
            return Err(format!("ceiling_dbfs = {} isn't between -60 and 0", self.ceiling_dbfs));
        }
        self.process.fault()?;
        each_sound(&self.checks, line, |c| c.fault(self.rate, self.ceiling_dbfs))?;
        Ok(self)
    }

    /// The plan with only its checks of `measure`: what a fault is meant to be found out by, without the
    /// time the rest take.
    pub fn only(&self, measure: &str) -> Plan {
        let mut plan = self.clone();
        plan.checks.retain(|c| c.measure.name() == measure);
        plan
    }

    /// The plan by files: without what of its pack's can only be seen in-process, said to be left out.
    pub(crate) fn by_files(&self) -> Plan {
        let mut plan = self.clone();
        if let Some(pack) = &mut plan.pack {
            let (out, checks) =
                plan.checks.into_iter().partition(|c| c.from_pack && in_process_only(c.measure));
            plan.checks = checks;
            let why = "it can't be seen in a file: the unit's own tests show it";
            pack.left_out.extend(Vec::<Check>::into_iter(out).map(|c| (word(c.measure), why.to_string())));
        }
        plan
    }

    /// A spec read. Refused, with the line, for a word it doesn't know, a key its measure has no use
    /// for, or anything that couldn't be measured.
    pub fn from_toml(text: &str) -> Result<Plan, String> {
        if parsed::<toml::Table>(text)?.contains_key("print") {
            return Err(
                "it has a [print], so it's for a finished sound: that's judged, not run. And a spec \
                        has a [print] or a [process], never both"
                    .into(),
            );
        }
        let w: Written = parsed(text)?;
        first_schema(w.schema)?;
        let (lines, own) = apart(text, w.check);
        let Written { name, rate, ceiling_dbfs, pack, stated, process, .. } = w;
        let plan = |checks, pack, ceiling: Option<f64>| {
            let ceiling_dbfs = ceiling_dbfs.or(ceiling).unwrap_or(minus_one());
            Plan { name: name.clone(), rate, ceiling_dbfs, process: process.clone(), checks, pack }
        };
        let Some(pack) = pack else {
            if stated.is_some() {
                return Err("[stated] is for a pack, and there's none: pack = \"...\"".into());
            }
            return plan(own, None, None).sound(|n| lines.get(n).copied());
        };
        let pack = Pack::of(&pack, false)?;
        // The spec's own first, as they're written, so what's wrong with one has its line.
        if !own.is_empty() {
            plan(own.clone(), None, pack.ceiling_dbfs).sound(|n| lines.get(n).copied())?;
        }
        let (checks, packed) = pack.with(&stated.unwrap_or_default(), own, crate::pack::WHY)?;
        plan(checks, Some(packed), pack.ceiling_dbfs).sound(|_| None)
    }
}
