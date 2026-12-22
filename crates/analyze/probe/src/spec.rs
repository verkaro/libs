//! The spec: what's measured, where, and what's expected. Written before the process is, and read
//! strictly.

use serde::{Deserialize, Serialize};

/// A spec file, `schema = 1`.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub name: String,
    pub rate: u32,
    /// The loudest any probe is played, dBFS (the torture set apart): −1 unless the spec says.
    pub ceiling_dbfs: f64,
    pub checks: Vec<Check>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    schema: u32,
    name: String,
    rate: u32,
    #[serde(default = "minus_one")]
    ceiling_dbfs: f64,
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
        }
    }
}

/// What a process is played.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Probe {
    Impulse,
    /// Farina's, 20 Hz to 20 kHz (or 0.45 of the rate), two seconds.
    Sweep,
    /// A whole-cycle tone, on a fresh unit for each place it's read.
    Tones,
    /// 1 kHz, −80 dBFS up to the ceiling by 1 dB, its phase unbroken, the last 100 ms of each read.
    LevelSteps,
    /// A tone from a quiet level to a loud one and back, three times.
    Bursts,
    /// The same with no tone: a constant.
    DcStep,
    /// A slow tone read from a crest, output against input.
    Xy,
    /// 19 and 20 kHz.
    TwinCcif,
    /// 60 Hz and 7 kHz, four to one.
    TwinSmpte,
    /// Whole-cycle tones from 2 to 20 kHz at three levels, each where what folds can be told apart.
    HighSines,
    /// A steady tone of a 48th of the rate, for what moves.
    Carrier,
    /// White.
    Noise,
    Speech,
    Silence,
    /// Noise in the left alone, then in both.
    Stereo,
    /// The rigs' own signals.
    Rigs,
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

use Axis::{Dbfs, Hz, Input};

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
    Attack "ms" [Bursts DcStep] None, ["at_dbfs" "from_dbfs" "at_hz" "loud_secs" "quiet_secs"]
        "The time for 63% of the change in gain when the level goes up, the mean of three. From -30 to -6 dBFS, 0.5 s loud and 1 s quiet, 1 kHz unless given.";
    Release "ms" [Bursts DcStep] None, ["at_dbfs" "from_dbfs" "at_hz" "loud_secs" "quiet_secs"]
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
        "Samples 20 dB over what's around them, for under a millisecond, and over -100 dBFS, in what comes out with the tone taken out of it. The tone is 1 kHz at -20 dBFS unless given.";
    Crosstalk "dB" [Stereo] None, ["at_dbfs"]
        "With noise in the left alone, the right out against the left out.";
    Balance "dB" [Stereo] None, ["at_dbfs"]
        "With the same noise in both, the left out against the right out.";
    Finite "" [Rigs] None, []
        "Every sample out a number, on the torture set, silence, DC, noise and a -300 dBFS tail, one channel and two.";
    Linear "" [Noise] None, []
        "Twice the level in is twice the level out, and two sounds together are the two apart, a swept tone among them, within -100 dB, up to -6 dBFS.";
    TimeInvariant "" [Noise] None, []
        "The same later: a sound 331 samples late comes back 331 samples late, within -100 dB.";
    Deterministic "" [Noise] None, []
        "A second run on a fresh unit is the same to the bit.";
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

    /// Whether it's so or isn't, rather than a number.
    pub(crate) fn is_flag(self) -> bool {
        self.unit().is_empty()
    }
}

impl Check {
    /// The keys that were given.
    fn given(&self) -> Vec<&'static str> {
        [
            ("method", self.method.is_some()),
            ("at_dbfs", self.at_dbfs.is_some()),
            ("at_hz", self.at_hz.is_some()),
            ("harmonic", self.harmonic.is_some()),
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
        let points: &[Point] = match &self.expect {
            Expect::Curve(p) => p,
            _ => &[],
        };
        match (info.axis, points.is_empty()) {
            (None, false) => return refuse(format!("{m} is one number, not a curve")),
            (Some(Input), true) => return refuse(format!("{m} is expected as a curve")),
            (Some(_), false) if axis.is_some_and(|a| self.given().contains(&a)) => {
                return refuse(format!("a curve's points say where: leave out {}", axis.unwrap_or_default()));
            }
            (Some(Dbfs), true) if self.at_dbfs.is_none() => return refuse(format!("{m} needs at_dbfs")),
            (Some(Hz), true) if self.at_hz.is_none() => return refuse(format!("{m} needs at_hz")),
            _ => {}
        }
        if self.measure.is_flag() != matches!(self.expect, Expect::Holds(_)) {
            return refuse(if self.measure.is_flag() {
                format!("{m} is so or isn't: expect = {{ holds = true }}")
            } else {
                format!("{m} is a number, in {}", info.unit)
            });
        }
        if self.measure == Measure::Harmonic && self.harmonic.is_none_or(|h| h < 2) {
            return refuse("it needs harmonic = 2 or more".into());
        }
        if self.measure == Measure::Phase && self.method == Some(Method::Sweep) {
            return refuse("a sweep gives no phase here: impulse or stepped".into());
        }
        // Everywhere it's read, and every time and level it names.
        let mut hz: Vec<f64> = self.at_hz.iter().chain(&self.below_hz).copied().collect();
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

impl Plan {
    /// A spec read. Refused, with the line, for a word it doesn't know, a key its measure has no use
    /// for, or anything that couldn't be measured.
    pub fn from_toml(text: &str) -> Result<Plan, String> {
        let w: Written = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_string())?;
        if w.schema != 1 {
            return Err(format!("schema {} isn't one this reads: 1 is", w.schema));
        }
        if !(8000..=384_000).contains(&w.rate) {
            return Err(format!("a rate of {} isn't between 8000 and 384000", w.rate));
        }
        if !(w.ceiling_dbfs >= -60.0 && w.ceiling_dbfs <= 0.0) {
            return Err(format!("ceiling_dbfs = {} isn't between -60 and 0", w.ceiling_dbfs));
        }
        if w.check.is_empty() {
            return Err("it has no checks".into());
        }
        for (n, c) in w.check.iter().enumerate() {
            let line = 1 + text[..c.span().start].matches('\n').count();
            c.get_ref()
                .fault(w.rate, w.ceiling_dbfs)
                .map_err(|why| format!("check {} at line {line}: {why}", n + 1))?;
        }
        let checks = w.check.into_iter().map(toml::Spanned::into_inner).collect();
        Ok(Plan { name: w.name, rate: w.rate, ceiling_dbfs: w.ceiling_dbfs, checks })
    }
}
