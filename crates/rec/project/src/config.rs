//! `dexter.yaml`: reading it strictly, writing a new one for `--init`, and the jackd command line.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::Deserialize;

use crate::{Error, MAX_TRACKS, exists, name};

pub const CONFIG_NAME: &str = "dexter.yaml";

/// The most `buffer:` the page sets, and the most the engine holds (a larger figure in a
/// `dexter.yaml` edited by hand is read, and held to this).
pub const MAX_BUFFER: f64 = 60.0;
/// An ekatrk project's settings. dexter-rs doesn't read ekatrk projects, but `--init` won't
/// write next to one.
const EKATRK_CONFIG_NAME: &str = "ekatrk.yaml";
const NOTES_NAME: &str = "notes.md";

/// A project's `dexter.yaml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub jack: JackConfig,
    /// The interface, by its `/dev/snd/by-id` name (else `by-path`), resolved to its `hw:N` at
    /// every start of JACK; when set, `jack.device` isn't used (`docs/kiosk.md`).
    pub interface: Option<String>,
    /// The loopback measured at each start of JACK (`docs/loopback.md`); none: `engine.yaml`'s.
    pub loopback: Option<crate::Loopback>,
    /// Shell commands `--jack` runs before starting jackd.
    pub setup: Vec<String>,
    pub tracks: Vec<TrackConfig>,
    /// Where PLAY sends its stereo mix: left, right.
    pub monitor: Vec<String>,
    /// Seconds of audio held in memory while the disk catches up.
    pub buffer: f64,
    /// Milliseconds of the fade where punches meet, applied on playback (`docs/fades.md`); 0:
    /// hard cuts.
    pub crossfade_ms: f64,
    /// MIX LEVEL: the monitor mix's level, dB around its headroom (`docs/utility.md`, "Tracks").
    pub mix_db: f64,
    /// AUTO INPUT: armed tracks play from tape in PLAY, their input in STOP and REC. On unless
    /// the project says `auto_input: false`; written by the page's checkbox only when it's first
    /// changed.
    pub auto_input: bool,
    /// The monitor mixes (`docs/monitor.md`); none: one, CONTROL ROOM, on `monitor`.
    pub mixes: Vec<MixConfig>,
    /// The page's MODE (`docs/monitor.md`): the `jack` section is this mode's.
    pub mode: SessionMode,
    /// Each mode's period, kept for switching to it.
    pub modes: Modes,
    /// What's set on a Focusrite beside the mixes (`docs/monitor.md`).
    pub focusrite: FocusriteConfig,
    /// Jumps to a mark, zero and the end wind there (`docs/locate.md`); none: they're at once.
    pub locate: Option<LocateConfig>,
}

/// How long a jump takes to wind (`docs/locate.md`), in seconds: about `near` for a near mark,
/// never over `far`.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocateConfig {
    #[serde(default = "LocateConfig::near")]
    pub near: f64,
    #[serde(default = "LocateConfig::far")]
    pub far: f64,
}

impl LocateConfig {
    /// The longest `far`.
    pub const MAX_S: f64 = 60.0;

    fn near() -> f64 {
        2.0
    }

    fn far() -> f64 {
        8.0
    }

    /// From a flag, `2,8`.
    pub fn parse(s: &str) -> Result<LocateConfig, String> {
        let n = |s: &str| s.trim().parse::<f64>().map_err(|_| "two numbers of seconds, as 2,8".to_string());
        let (near, far) = s.split_once(',').ok_or("two numbers of seconds, as 2,8")?;
        let l = LocateConfig { near: n(near)?, far: n(far)? };
        l.check().map(|()| l)
    }

    /// Whether the seconds make sense.
    pub fn check(&self) -> Result<(), String> {
        if self.near > 0.0 && self.far >= self.near && self.far <= Self::MAX_S {
            return Ok(());
        }
        Err(format!(
            "locate's near and far are seconds: near above 0, far at least near and at most {}",
            Self::MAX_S
        ))
    }
}

/// What Dexter sets on a Focusrite interface beside its mixes (`docs/monitor.md`, "On a
/// Focusrite interface"); each left out is left as the interface has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FocusriteConfig {
    /// ALT: lines 3–4 as the monitor's other pair, or not.
    pub speaker_switching: Option<bool>,
}

impl FocusriteConfig {
    pub fn is_empty(&self) -> bool {
        *self == FocusriteConfig::default()
    }

    /// As a line's value: `{speaker_switching: false}`.
    pub fn yaml(&self) -> String {
        match self.speaker_switching {
            Some(on) => format!("{{speaker_switching: {on}}}"),
            None => "{}".into(),
        }
    }
}

/// The most monitor mixes a project has.
pub const MAX_MIXES: usize = 8;

/// A monitor mix (`docs/monitor.md`): its name, the two ports its tape return goes to (left,
/// right; empty: nowhere until it's patched), and whether it's the control room's, which SOLO
/// is heard in. On a Focusrite, `hw` names the interface's outputs it reaches (left, right, and
/// another pair if it goes two places), and `follows` the mix whose levels and tape return it
/// shares.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MixConfig {
    pub name: String,
    pub out: Vec<String>,
    pub control: bool,
    pub hw: Vec<String>,
    pub follows: Option<String>,
    /// On a Focusrite: the talkback is heard in it while TALK is held.
    pub talkback: bool,
}

impl MixConfig {
    /// The mix as a line of the list: `- {name: AUX 1, out: [a, b]}`, or with `hw` and no
    /// `out`, `- {name: AUX 1, hw: [LINE 1, LINE 2]}`.
    pub fn yaml_item(&self) -> String {
        let mut b = format!("- {{name: {}", quote(&self.name, true));
        if !self.out.is_empty() || (self.hw.is_empty() && self.follows.is_none()) {
            let _ = write!(b, ", out: {}", list(&self.out));
        }
        if !self.hw.is_empty() {
            let _ = write!(b, ", hw: {}", list(&self.hw));
        }
        if let Some(f) = &self.follows {
            let _ = write!(b, ", follows: {}", quote(f, true));
        }
        if self.control {
            b.push_str(", control: true");
        }
        if self.talkback {
            b.push_str(", talkback: true");
        }
        b.push('}');
        b
    }
}

/// The page's MODE (`docs/monitor.md`): TRACKING, a small period to keep a band tight, or
/// OVERDUB, a safer one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SessionMode {
    #[default]
    Overdub,
    Tracking,
}

impl SessionMode {
    /// As `dexter.yaml` has it: `overdub` or `tracking`.
    pub fn name(self) -> &'static str {
        match self {
            SessionMode::Overdub => "overdub",
            SessionMode::Tracking => "tracking",
        }
    }

    pub fn parse(s: &str) -> Option<SessionMode> {
        [SessionMode::Overdub, SessionMode::Tracking].into_iter().find(|m| m.name() == s)
    }

    /// Its period when nothing says otherwise: 64 × 2 and 256 × 3 (Warren, 2026-10-13).
    pub fn default_period(self) -> ModePeriod {
        match self {
            SessionMode::Tracking => ModePeriod { period: 64, periods: 2, latency: None },
            SessionMode::Overdub => ModePeriod { period: 256, periods: 3, latency: None },
        }
    }
}

/// A mode's JACK period and periods, and JACK's extra input and output latency measured at it,
/// when known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModePeriod {
    pub period: i64,
    pub periods: i64,
    pub latency: Option<(i64, i64)>,
}

impl ModePeriod {
    /// As a flow map: `{period: 64, periods: 2, input_latency: 0, output_latency: 0}`.
    pub fn yaml(&self) -> String {
        let mut b = format!("{{period: {}, periods: {}", self.period, self.periods);
        if let Some((i, o)) = self.latency {
            let _ = write!(b, ", input_latency: {i}, output_latency: {o}");
        }
        b.push('}');
        b
    }
}

/// Each mode's period, as kept (`modes:`); none kept: the mode's default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub tracking: Option<ModePeriod>,
    pub overdub: Option<ModePeriod>,
}

impl Modes {
    pub fn get(&self, m: SessionMode) -> Option<ModePeriod> {
        match m {
            SessionMode::Tracking => self.tracking,
            SessionMode::Overdub => self.overdub,
        }
    }

    pub fn set(&mut self, m: SessionMode, p: ModePeriod) {
        match m {
            SessionMode::Tracking => self.tracking = Some(p),
            SessionMode::Overdub => self.overdub = Some(p),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.tracking.is_none() && self.overdub.is_none()
    }

    /// As a flow map, for `modes:`.
    pub fn yaml(&self) -> String {
        let mut parts = Vec::new();
        for m in [SessionMode::Tracking, SessionMode::Overdub] {
            if let Some(p) = self.get(m) {
                parts.push(format!("{}: {}", m.name(), p.yaml()));
            }
        }
        format!("{{{}}}", parts.join(", "))
    }
}

/// How to run jackd: the suite's settings, which `dexter.yaml`'s `jack:` section is read into.
pub use jack_server::Settings as JackConfig;

/// One track in the project's list.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrackConfig {
    pub name: String,
    /// A number from the physical input list, or a JACK port name.
    pub input: String,
    /// The port its direct out (`out_NN`, every track has one) is connected to at every start:
    /// what the patch bay last connected it to. Empty: none.
    pub out: String,
    /// In the monitor mix, or not. None said: in it unless it has an `out:` (as before direct
    /// outs were every track's).
    pub mix: Option<bool>,
    /// How many frames later this input's audio arrives than JACK reports, e.g. 5 for an
    /// OctoPre's inputs over ADAT. Overdubs on the track are placed that much earlier.
    pub offset: i64,
    /// Put away: the engine leaves it out, but it keeps its number, its files and its place
    /// (`docs/utility.md`, "Tracks").
    pub hidden: bool,
}

/// A track's input when it has none of its own: it's routed to in the patch bay.
pub const UNPATCHED: &str = "none";

impl TrackConfig {
    /// Whether it's in the monitor mix: as said, else unless it has an `out:`.
    pub fn in_mix(&self) -> bool {
        self.mix.unwrap_or(self.out.trim().is_empty())
    }

    /// The track as a line of the list: `- {name: Kick, input: 1, out: …, offset: 5}`.
    pub fn yaml_item(&self) -> String {
        let mut b = format!("- {{name: {}, input: {}", quote(&self.name, true), quote(&self.input, true));
        if !self.out.is_empty() {
            let _ = write!(b, ", out: {}", quote(&self.out, true));
        }
        if let Some(m) = self.mix {
            let _ = write!(b, ", mix: {m}");
        }
        if self.offset != 0 {
            let _ = write!(b, ", offset: {}", self.offset);
        }
        if self.hidden {
            b.push_str(", hidden: true");
        }
        b.push('}');
        b
    }
}

impl Default for Config {
    fn default() -> Config {
        Config {
            jack: JackConfig::default(),
            interface: None,
            loopback: None,
            setup: Vec::new(),
            tracks: Vec::new(),
            monitor: Vec::new(),
            buffer: 10.0,
            crossfade_ms: 5.0,
            mix_db: 0.0,
            auto_input: true,
            mixes: Vec::new(),
            mode: SessionMode::Overdub,
            modes: Modes::default(),
            focusrite: FocusriteConfig::default(),
            locate: None,
        }
    }
}

// The file as written: every key optional, so a missing (or empty) one keeps its default.

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    jack: Option<RawJack>,
    interface: Option<String>,
    loopback: Option<crate::RawLoopback>,
    setup: Option<Vec<String>>,
    tracks: Option<Vec<RawTrack>>,
    monitor: Option<Vec<String>>,
    format: Option<String>,
    buffer: Option<f64>,
    crossfade_ms: Option<f64>,
    mix_db: Option<f64>,
    auto_input: Option<bool>,
    mixes: Option<Vec<RawMix>>,
    mode: Option<String>,
    modes: Option<RawModes>,
    focusrite: Option<RawFocusrite>,
    locate: Option<LocateConfig>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct RawFocusrite {
    speaker_switching: Option<bool>,
}

impl RawFocusrite {
    pub fn focusrite(self) -> FocusriteConfig {
        FocusriteConfig { speaker_switching: self.speaker_switching }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawMix {
    name: String,
    out: Option<Vec<String>>,
    control: Option<bool>,
    hw: Option<Vec<String>>,
    follows: Option<String>,
    talkback: Option<bool>,
}

impl RawMix {
    pub fn mix(self) -> MixConfig {
        MixConfig {
            name: self.name,
            out: self.out.unwrap_or_default(),
            control: self.control.unwrap_or(false),
            hw: self.hw.unwrap_or_default(),
            follows: self.follows,
            talkback: self.talkback.unwrap_or(false),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModes {
    tracking: Option<RawModePeriod>,
    overdub: Option<RawModePeriod>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawModePeriod {
    period: i64,
    periods: i64,
    input_latency: Option<i64>,
    output_latency: Option<i64>,
}

impl RawModePeriod {
    fn mode_period(self) -> ModePeriod {
        let latency = match (self.input_latency, self.output_latency) {
            (None, None) => None,
            (i, o) => Some((i.unwrap_or(0), o.unwrap_or(0))),
        };
        ModePeriod { period: self.period, periods: self.periods, latency }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawJack {
    driver: Option<String>,
    device: Option<String>,
    rate: Option<i64>,
    period: Option<i64>,
    periods: Option<i64>,
    input_latency: Option<i64>,
    output_latency: Option<i64>,
    realtime: Option<bool>,
    server_args: Option<Vec<String>>,
    driver_args: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RawTrack {
    name: Option<String>,
    input: Option<String>,
    out: Option<String>,
    mix: Option<bool>,
    offset: Option<i64>,
    hidden: Option<bool>,
}

fn set<T>(field: &mut T, v: Option<T>) {
    if let Some(v) = v {
        *field = v;
    }
}

impl RawJack {
    pub fn apply(self, d: &mut JackConfig) {
        set(&mut d.driver, self.driver);
        set(&mut d.device, self.device);
        set(&mut d.rate, self.rate);
        set(&mut d.period, self.period);
        set(&mut d.periods, self.periods);
        set(&mut d.input_latency, self.input_latency);
        set(&mut d.output_latency, self.output_latency);
        set(&mut d.realtime, self.realtime);
        set(&mut d.server_args, self.server_args);
        set(&mut d.driver_args, self.driver_args);
    }
}

impl RawTrack {
    pub fn track(self) -> TrackConfig {
        TrackConfig {
            name: self.name.unwrap_or_default(),
            input: self.input.unwrap_or_default(),
            out: self.out.unwrap_or_default(),
            mix: self.mix,
            offset: self.offset.unwrap_or_default(),
            hidden: self.hidden.unwrap_or_default(),
        }
    }
}

impl RawConfig {
    fn into_config(self) -> Result<Config, String> {
        let mut c = Config::default();
        if let Some(j) = self.jack {
            j.apply(&mut c.jack);
        }
        c.interface = self.interface.filter(|i| !i.trim().is_empty());
        c.loopback = self.loopback.map(|l| l.parse()).transpose()?;
        set(&mut c.setup, self.setup);
        if let Some(tracks) = self.tracks {
            c.tracks = tracks.into_iter().map(RawTrack::track).collect();
        }
        set(&mut c.monitor, self.monitor);
        // A setting once; what `dexter.yaml` had by default still opens.
        if let Some(f) = self.format.filter(|f| f != "s24") {
            return Err(format!(
                "format is {f}: Dexter records 24-bit only. Take the line out: takes already recorded still play"
            ));
        }
        set(&mut c.buffer, self.buffer);
        set(&mut c.crossfade_ms, self.crossfade_ms);
        set(&mut c.mix_db, self.mix_db);
        set(&mut c.auto_input, self.auto_input);
        if let Some(mixes) = self.mixes {
            c.mixes = mixes.into_iter().map(RawMix::mix).collect();
        }
        if let Some(f) = self.focusrite {
            c.focusrite = f.focusrite();
        }
        c.locate = self.locate;
        if let Some(m) = self.mode {
            c.mode = SessionMode::parse(&m).ok_or("mode must be overdub or tracking")?;
        }
        if let Some(m) = self.modes {
            c.modes = Modes {
                tracking: m.tracking.map(RawModePeriod::mode_period),
                overdub: m.overdub.map(RawModePeriod::mode_period),
            };
        }
        Ok(c)
    }
}

/// The lowest rate recorded (Warren, 2026-12-26: "no less than 48kHz 24bit is recorded").
pub const MIN_RATE: i64 = 48000;

/// Refuses a rate below [`MIN_RATE`]: "rate is 44100: Dexter records at 48 kHz or more".
pub fn check_rate(rate: i64) -> Result<(), String> {
    if rate < MIN_RATE {
        return Err(format!("rate is {rate}: Dexter records at {} kHz or more", MIN_RATE / 1000));
    }
    Ok(())
}

/// Reads path strictly: a misspelt key is an error, with its line.
pub fn load_config(path: &Path) -> Result<Config, Error> {
    let text = fs::read_to_string(path).map_err(|e| Error::io(path, e))?;
    let raw: RawConfig = if text.lines().all(|l| l.trim().is_empty() || l.trim_start().starts_with('#')) {
        RawConfig::default() // an empty file: all defaults
    } else {
        serde_saphyr::from_str(&text).map_err(|e| Error(format!("{}: {}", path.display(), yaml_error(&e))))?
    };
    let mut c = raw.into_config().map_err(|e| Error(format!("{}: {e}", path.display())))?;
    if c.tracks.len() > MAX_TRACKS {
        return Err(Error(format!("{}: {}", path.display(), too_many(c.tracks.len()))));
    }
    whole_banks(&mut c.tracks);
    c.validate(path)?;
    Ok(c)
}

/// The first line of the parser's error, e.g. "line 2 column 1: unknown field `formt`, expected
/// one of …". The rest draws the line in question, which is too much for one error line.
fn yaml_error(e: &serde_saphyr::Error) -> String {
    let s = e.to_string();
    let first = s.lines().next().unwrap_or_default();
    first.strip_prefix("error: ").unwrap_or(first).to_string()
}

impl Config {
    fn validate(&self, path: &Path) -> Result<(), Error> {
        let p = path.display();
        let j = &self.jack;
        if j.driver.is_empty() {
            return Err(Error(format!("{p}: jack.driver is empty")));
        }
        if j.rate <= 0 || j.period <= 0 {
            return Err(Error(format!("{p}: jack.rate and jack.period must be set")));
        }
        if j.rate > u32::MAX as i64 {
            return Err(Error(format!("{p}: jack.rate is too high")));
        }
        check_rate(j.rate).map_err(|e| Error(format!("{p}: jack.{e}")))?;
        if !self.buffer.is_finite() || self.buffer < 1.0 {
            return Err(Error(format!("{p}: buffer must be at least 1 (seconds)")));
        }
        if !(0.0..=100.0).contains(&self.crossfade_ms) {
            return Err(Error(format!("{p}: crossfade_ms must be from 0 to 100")));
        }
        if !(-24.0..=12.0).contains(&self.mix_db) {
            return Err(Error(format!("{p}: mix_db must be from -24 to 12")));
        }
        check_mixes(&self.mixes).map_err(|e| Error(format!("{p}: {e}")))?;
        if let Some(l) = &self.locate {
            l.check().map_err(|e| Error(format!("{p}: {e}")))?;
        }
        for m in [SessionMode::Tracking, SessionMode::Overdub] {
            if self.modes.get(m).is_some_and(|mp| mp.period <= 0 || mp.periods <= 0) {
                return Err(Error(format!("{p}: modes.{}'s period and periods must be above 0", m.name())));
            }
        }
        for (i, t) in self.tracks.iter().enumerate() {
            if t.input.trim().is_empty() {
                return Err(Error(format!("{p}: track {} has no input", i + 1)));
            }
        }
        Ok(())
    }

    /// The interface isn't there: the same settings on JACK's dummy driver, at the same rate
    /// and period, with as many inputs and outputs as the tracks and the monitor name (at least
    /// 8 and 2; 16 inputs with no track list). No setup commands: they're the interface's.
    pub fn on_dummy(&self) -> Config {
        let mut captures = if self.tracks.is_empty() { 16 } else { self.tracks.len().max(8) };
        let mut playbacks = 2;
        let numbered = |port: &str, kind: &str| port.trim().strip_prefix(kind)?.parse::<usize>().ok();
        for t in &self.tracks {
            // A number, a range of them, or a port name.
            let last = t.input.trim().rsplit('-').next().and_then(|n| n.parse::<usize>().ok());
            captures = captures.max(last.or(numbered(&t.input, "system:capture_")).unwrap_or(0));
            playbacks = playbacks.max(numbered(&t.out, "system:playback_").unwrap_or(0));
        }
        for m in &self.monitor {
            playbacks = playbacks.max(numbered(m, "system:playback_").unwrap_or(0));
        }
        let jack = self.jack.on_dummy(captures, playbacks);
        Config { jack, interface: None, setup: Vec::new(), ..self.clone() }
    }

    /// Every mix: `mixes:`, with the control room marked (the first that follows none, if none
    /// is), else one, CONTROL ROOM, on `monitor:`.
    pub fn mixes_all(&self) -> Vec<MixConfig> {
        if self.mixes.is_empty() {
            return vec![MixConfig {
                name: "CONTROL ROOM".into(),
                out: self.monitor.clone(),
                control: true,
                ..MixConfig::default()
            }];
        }
        let mut m = self.mixes.clone();
        if !m.iter().any(|m| m.control)
            && let Some(first) = m.iter_mut().find(|m| m.follows.is_none())
        {
            first.control = true;
        }
        m
    }

    /// The mixes the engine runs, each a tape return and a level for every track: every mix
    /// but those that follow another (they're the interface's alone).
    pub fn mixes_run(&self) -> Vec<MixConfig> {
        self.mixes_all().into_iter().filter(|m| m.follows.is_none()).collect()
    }

    /// A mode's period: the `jack` section's for the mode it's in (with its latencies), else as
    /// kept in `modes:`, else the mode's default.
    pub fn mode_period(&self, m: SessionMode) -> ModePeriod {
        if m == self.mode {
            let j = &self.jack;
            return ModePeriod {
                period: j.period,
                periods: j.periods,
                latency: Some((j.input_latency, j.output_latency)),
            };
        }
        self.modes.get(m).unwrap_or(m.default_period())
    }

    /// What JACK runs on, for people: the interface, else the ALSA device, else the driver.
    pub fn device_text(&self) -> String {
        match (&self.interface, self.jack.driver.as_str()) {
            (Some(i), "alsa") => i.clone(),
            (_, "alsa") => self.jack.device.clone(),
            (_, d) => d.to_string(),
        }
    }

    /// The interface and loopback lines, when they're set.
    fn rig_lines(&self) -> String {
        let mut b = String::new();
        if let Some(i) = &self.interface {
            let _ = write!(
                b,
                "\n# The interface, by its name in /dev/snd/by-id (or by-path): found at every start of\n\
                 # JACK, wherever it's plugged in. While it's set, jack.device isn't used.\ninterface: {}\n",
                quote(i, false)
            );
        }
        if let Some(l) = &self.loopback {
            let _ = write!(
                b,
                "\n# The loopback measured at each start of JACK: off, first (the first output into the\n\
                 # first input), or {{out: PORT, in: PORT}} (docs/loopback.md).\nloopback: {}\n",
                l.yaml()
            );
        }
        b
    }

    /// The config as a file, with comments, for people to edit. Strings are plain where that
    /// stays valid, else JSON strings.
    pub fn to_yaml(&self) -> String {
        let mut b = String::new();
        let j = &self.jack;
        let _ = write!(
            b,
            r#"# dexter project settings. dexter reads this from the project directory.
# dexter --init never overwrites it. Misspelt keys are reported, not ignored.

# JACK server, for dexter --jack. dexter refuses to record if the running server's
# sample rate differs from rate, and warns if the period differs.
jack:
{}
{}
# Shell commands dexter --jack runs before starting jackd, in order. A failing
# command is shown as a warning; jackd starts anyway. For example, to clock an
# interface from ADAT and check it locked:
#   - amixer -c USB sset 'Clock Source Clock Source' ADAT
#   - sleep 0.5; amixer -c USB sget 'Sync Status' | grep -q "Item0: 'Locked'"
setup:
"#,
            jack_lines(j),
            self.rig_lines()
        );
        for s in &self.setup {
            let _ = writeln!(b, "  - {}", quote(s, false));
        }
        b.push_str(
            r#"
# One mono file per track. input is a number from dexter --list or a JACK port
# name; name goes into the file name. A project has
# 8, 16 or 24: a list of 14 is 16, the last two blank. With none, every physical input is
# recorded. Every track also plays out of a direct out of its own (dexter:out_NN);
# out, if given, is the port it's connected to (e.g. out: system:playback_3), which
# the patch bay sets. mix: false takes a track out of the monitor mix (a track with
# an out and no mix: is out of it, as before). offset, if given, is how
# many frames later the input arrives than JACK reports (e.g. 5 for an OctoPre
# over ADAT next to the Clarett's own inputs); overdubs are placed to match.
tracks:
"#,
        );
        if self.tracks.is_empty() {
            b.push_str("  []\n");
        }
        for t in &self.tracks {
            let _ = writeln!(b, "  {}", t.yaml_item());
        }
        let _ = write!(
            b,
            r#"
# Where PLAY sends its stereo mix of the tracks in the mix: left, right (e.g.
# [system:playback_1, system:playback_2]). [] (the default): nowhere until it's patched;
# the patch bay connects dexter:monitor_L and _R, and keeps them here.
monitor: {}

buffer: {}   # seconds of audio held in memory while the disk catches up
crossfade_ms: {}   # the fade where punches meet, on playback and export; 0: hard cuts
mix_db: {}   # MIX LEVEL: the monitor mix, in dB around its headroom (-24 to 12)
"#,
            list(&self.monitor),
            self.buffer,
            self.crossfade_ms,
            self.mix_db
        );
        if !self.mixes.is_empty() {
            b.push_str(
                "\n# The monitor mixes (docs/monitor.md): each a name and the two ports its tape return goes\n\
                 # to; control: true marks the control room's, which SOLO is heard in.\nmixes:\n",
            );
            for m in &self.mixes {
                let _ = writeln!(b, "  {}", m.yaml_item());
            }
        }
        if !self.focusrite.is_empty() {
            let _ = write!(
                b,
                "\n# What's set on a Focusrite interface beside the mixes (docs/monitor.md).\nfocusrite: {}\n",
                self.focusrite.yaml()
            );
        }
        if let Some(l) = &self.locate {
            let _ = write!(
                b,
                "\n# Jumps to a mark, zero and the end wind there, in seconds: near for a near mark, never\n\
                 # over far (docs/locate.md). Without this line they're at once.\n\
                 locate: {{near: {}, far: {}}}\n",
                l.near, l.far
            );
        }
        if !self.modes.is_empty() || self.mode != SessionMode::Overdub {
            let _ = write!(
                b,
                r#"
# The page's MODE (docs/monitor.md): tracking, a small period to keep a band tight, or
# overdub, a safer one. The jack section is the mode's; modes keeps each one's period.
mode: {}
modes: {}
"#,
                self.mode.name(),
                self.modes.yaml()
            );
        }
        b
    }
}

/// The most outputs a mix reaches on an interface: four pairs.
pub const MAX_MIX_HW: usize = 8;

/// Whether a list of mixes holds together: names, outputs, the control room, who follows whom.
pub fn check_mixes(mixes: &[MixConfig]) -> Result<(), String> {
    if mixes.len() > MAX_MIXES {
        return Err(format!("at most {MAX_MIXES} mixes"));
    }
    for (i, m) in mixes.iter().enumerate() {
        if m.name.trim().is_empty() || m.name != m.name.trim() {
            return Err(format!("mix {} needs a name, without spaces around it", i + 1));
        }
        if mixes[..i].iter().any(|o| o.name == m.name) {
            return Err(format!("two mixes are called {}", m.name));
        }
        if m.out.len() > 2 {
            return Err(format!("mix {}'s out is two ports at most: left, right", m.name));
        }
        if m.hw.len() % 2 != 0 || m.hw.len() > MAX_MIX_HW || m.hw.iter().any(|o| o.trim().is_empty()) {
            return Err(format!("mix {}'s hw is the interface's outputs in pairs: left, right", m.name));
        }
        if let Some(f) = &m.follows {
            match mixes.iter().find(|o| o.name == *f) {
                None => return Err(format!("mix {} follows {f}, which isn't one of the mixes", m.name)),
                Some(o) if o.follows.is_some() || o.name == m.name => {
                    return Err(format!("mix {} follows {f}, which follows another", m.name));
                }
                Some(_) if m.control => {
                    return Err(format!("mix {} follows another, so it isn't the control room's", m.name));
                }
                Some(_) if m.talkback => {
                    return Err(format!("mix {} follows another, so it doesn't hear the talkback", m.name));
                }
                Some(_) => {}
            }
        }
    }
    if mixes.iter().filter(|m| m.control).count() > 1 {
        return Err("only one mix is the control room's".into());
    }
    if !mixes.is_empty() && mixes.iter().all(|m| m.follows.is_some()) {
        return Err("every mix follows another".into());
    }
    Ok(())
}

/// The jack section, with its comments lined up.
pub fn jack_lines(j: &JackConfig) -> String {
    let rows: [(String, &str); 10] = [
        (format!("driver: {}", quote(&j.driver, false)), ""),
        (format!("device: {}", quote(&j.device, false)), ""),
        (format!("rate: {}", j.rate), ""),
        (format!("period: {}", j.period), ""),
        (format!("periods: {}", j.periods), "alsa only"),
        (
            format!("input_latency: {}", j.input_latency),
            "alsa only: extra capture latency in frames (measure with latency-test)",
        ),
        (format!("output_latency: {}", j.output_latency), "alsa only: extra playback latency in frames"),
        (format!("realtime: {}", j.realtime), ""),
        (
            format!("server_args: {}", list(&j.server_args)),
            r#"more jackd options before -d, e.g. ["-P", "70"]"#,
        ),
        (
            format!("driver_args: {}", list(&j.driver_args)),
            r#"more driver options, e.g. for dummy: ["-C", "16"]"#,
        ),
    ];
    let lines: Vec<String> = rows
        .iter()
        .map(|(kv, note)| if note.is_empty() { format!("  {kv}") } else { format!("  {kv:<22} # {note}") })
        .collect();
    lines.join("\n")
}

pub fn list(items: &[String]) -> String {
    let q: Vec<String> = items.iter().map(|s| quote(s, true)).collect();
    format!("[{}]", q.join(", "))
}

/// A string as YAML: plain where that is valid here (`flow`: inside `[…]` or `{…}`), else a JSON string, which is valid YAML and easier to edit than
/// YAML's single quotes.
pub fn quote(s: &str, flow: bool) -> String {
    if plain_ok(s, flow) { s.to_string() } else { double_quoted(s) }
}

/// A JSON string, with every control character escaped (YAML allows fewer raw ones than JSON).
fn double_quoted(s: &str) -> String {
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => q.push_str("\\\""),
            '\\' => q.push_str("\\\\"),
            '\n' => q.push_str("\\n"),
            '\t' => q.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(q, "\\u{:04x}", c as u32);
            }
            c => q.push(c),
        }
    }
    q.push('"');
    q
}

fn plain_ok(s: &str, flow: bool) -> bool {
    let Some(first) = s.chars().next() else { return false };
    let second = s.chars().nth(1);
    if s.starts_with(char::is_whitespace) || s.ends_with(char::is_whitespace) {
        return false;
    }
    if s.chars().any(|c| c.is_control()) {
        return false;
    }
    if "#[]{},&*!|>'\"%@`".contains(first) {
        return false;
    }
    if "-?:".contains(first) && second.is_none_or(char::is_whitespace) {
        return false;
    }
    if s.contains(": ") || s.contains(" #") || s.ends_with(':') {
        return false;
    }
    if flow && s.contains([',', '[', ']', '{', '}']) {
        return false;
    }
    !resolves_to_other(s)
}

/// Whether a plain scalar would read as something other than a string: a bool or null (in YAML
/// 1.1's wider sense too, which some readers still use), a number, a date or a time.
fn resolves_to_other(s: &str) -> bool {
    const WORDS: [&str; 12] =
        ["true", "false", "yes", "no", "on", "off", "y", "n", "null", "~", ".inf", ".nan"];
    let lower = s.to_ascii_lowercase();
    if WORDS.contains(&lower.as_str()) || matches!(lower.as_str(), "-.inf" | "+.inf") {
        return true;
    }
    let body = s.strip_prefix(['+', '-']).unwrap_or(s);
    let numeric_start = body.starts_with(|c: char| c.is_ascii_digit())
        || (body.starts_with('.') && body[1..].starts_with(|c: char| c.is_ascii_digit()));
    numeric_start && s.chars().all(|c| c.is_ascii_alphanumeric() || "._:+-".contains(c))
}

/// Writes a new project's `dexter.yaml` (c, from source) and `notes.md` in dir, never over
/// either. With no track list, as many tracks as asked for, 8, 16 or 24, each bank of eight on
/// the inputs given (whose they are), however many the interface has: see [`bank_input`]; with
/// none given, inputs 1 to 8 by number. A list wins over the number asked for. The
/// monitor stays as c has it, none unless a template or rig says: it's patched in the patch bay
/// (the user, 2026-10-03), so it never lands on outputs a console's channels are on.
pub fn write_new(
    dir: &Path,
    mut c: Config,
    source: &str,
    (inputs, whose): (&[String], &str),
    tracks: usize,
    offset: i64,
    out: &mut dyn Write,
) -> Result<(), Error> {
    if tracks == 0 || !tracks.is_multiple_of(BANK) || tracks > MAX_TRACKS {
        return Err(Error(format!("a new project has 8, 16 or 24 tracks, not {tracks}")));
    }
    fs::create_dir_all(dir).map_err(|e| Error::io(dir, e))?;
    for name in [CONFIG_NAME, EKATRK_CONFIG_NAME] {
        let path = dir.join(name);
        if exists(&path) {
            return Err(Error(format!("{} already exists; not touching it", path.display())));
        }
    }
    let path = dir.join(CONFIG_NAME);
    let say = |out: &mut dyn Write, s: String| writeln!(out, "{s}").map_err(|e| Error(e.to_string()));
    say(out, format!("JACK settings from {source}"))?;

    // A project of its own starts with an aux mix for a performer beside the control room's, as
    // the template or rig has none (Warren, 2026-10-18); projects recorded before keep the one.
    if c.mixes.is_empty() {
        c.mixes = vec![
            MixConfig {
                name: "CONTROL ROOM".into(),
                out: c.monitor.clone(),
                control: true,
                ..MixConfig::default()
            },
            MixConfig { name: "AUX 1".into(), ..MixConfig::default() },
        ];
        say(out, "Mixes: CONTROL ROOM and AUX 1".to_string())?;
    }

    if c.tracks.len() > MAX_TRACKS {
        return Err(Error(format!("{source}: {}", too_many(c.tracks.len()))));
    }
    whole_banks(&mut c.tracks);
    if !c.tracks.is_empty() {
        say(out, format!("Tracks: {}, as {source} lists them", c.tracks.len()))?;
    } else {
        c.tracks = (1..=tracks)
            .map(|n| {
                let (name, input) = match inputs {
                    [] => (format!("track {n:02}"), n.to_string()),
                    _ => {
                        let p = &inputs[bank_input(n, inputs.len())];
                        (port_short_name(p).to_string(), p.clone())
                    }
                };
                TrackConfig { name, input, offset, ..TrackConfig::default() }
            })
            .collect();
        let banks = match tracks {
            BANK => "a bank of eight".to_string(),
            n => format!("{n}, each bank of eight"),
        };
        let said = match inputs.len() {
            0 => format!("Tracks: {banks} on inputs 1 to 8"),
            n if n < BANK => {
                format!("Tracks: {banks} on the {n} physical inputs {whose}, round again")
            }
            n => format!("Tracks: {banks} on inputs 1 to 8 of the {n} physical inputs {whose}"),
        };
        say(out, said)?;
    }
    create_new(&path, &c.to_yaml())?;
    say(out, format!("Wrote {}", path.display()))?;
    let notes = dir.join(NOTES_NAME);
    if !exists(&notes) {
        let text = format!(
            "# {}\n\n(Your notes. dexter never reads or changes this file.)\n\n\
             Date:\nPlace:\nPerformers:\nProgramme:\nMicrophones and positions:\nPreamp gains:\n\n## Takes\n\n",
            name(dir)
        );
        create_new(&notes, &text)?;
        say(out, format!("Wrote {}", notes.display()))?;
    }
    Ok(())
}

/// The deck's banks: eight tracks each.
pub const BANK: usize = 8;

/// Fills up a list's last bank: a project is one, two or three machines of eight (Warren,
/// 2026-12-27), so a list of 14 is 16, the last two blank and unpatched. None listed stays none:
/// every input is a track then. The file itself has them once the list is next saved.
pub fn whole_banks(tracks: &mut Vec<TrackConfig>) {
    for n in tracks.len() + 1..=tracks.len().next_multiple_of(BANK) {
        tracks.push(TrackConfig {
            name: format!("track {n:02}"),
            input: UNPATCHED.into(),
            ..TrackConfig::default()
        });
    }
}

/// The tracks of a project that lists none: each of the interface's inputs, up to the most there
/// can be, in whole banks.
pub fn every_input(inputs: &[String]) -> Vec<TrackConfig> {
    let mut all = (inputs.iter().take(MAX_TRACKS))
        .map(|p| TrackConfig { name: port_short_name(p).into(), input: p.clone(), ..TrackConfig::default() })
        .collect();
    whole_banks(&mut all);
    all
}

/// Why a list of n tracks is refused.
pub fn too_many(n: usize) -> String {
    format!("{n} tracks; at most {MAX_TRACKS}, three machines of eight")
}

/// The input track n (from 1) takes by default, as an index into count inputs: the bank's
/// position, so tracks 1 to 8 take inputs 1 to 8, and so do 9 to 16, and every bank after; round
/// the inputs again when there are fewer than eight. Never the interface's inputs past eight (an
/// S/PDIF pair, say): those are routed to by hand.
pub fn bank_input(n: usize, count: usize) -> usize {
    (n - 1) % BANK % count
}

/// A track's input as a number from the physical input list, when it is one: past the count, it
/// goes round again, as the banks do, so the eight a project without JACK started with open on a
/// smaller interface. None for a port name, a range, or no inputs.
pub fn input_number(input: &str, count: usize) -> Option<usize> {
    let n: usize = input.trim().parse().ok()?;
    (n >= 1 && count > 0).then(|| (n - 1) % count + 1)
}

/// Writes a file that mustn't exist yet.
pub fn create_new(path: &Path, text: &str) -> Result<(), Error> {
    let mut f = fs::File::create_new(path).map_err(|e| Error::io(path, e))?;
    f.write_all(text.as_bytes()).map_err(|e| Error::io(path, e))
}

/// The part of a JACK port name after its client, e.g. `capture_1`.
pub fn port_short_name(port: &str) -> &str {
    port.rsplit_once(':').map_or(port, |(_, p)| p)
}

/// Reads dir's settings without opening the project: its `dexter.yaml`, else the template's, if
/// there is one, else the built-in defaults. The second value says which.
pub fn settings_or(dir: &Path, template: Option<&Path>) -> Result<(Config, String), Error> {
    let path = dir.join(CONFIG_NAME);
    if exists(&path) {
        return Ok((load_config(&path)?, path.display().to_string()));
    }
    if let Some(def) = template {
        return Ok((load_config(def)?, def.display().to_string()));
    }
    Ok((Config::default(), "built-in defaults".into()))
}

impl Error {
    pub fn io(path: &Path, e: io::Error) -> Error {
        Error(format!("{}: {e}", path.display()))
    }
}
