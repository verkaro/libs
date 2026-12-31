//! The recorder deck's transport: its state and its rules (README, "The deck"). It knows
//! nothing about audio. Once per block it tells an [`Audio`] backend what each track carries, and
//! the backend does it and reports levels. The simulated backend and the JACK backend share
//! these rules.
//!
//! Moved in from Dexter's `crates/deck` on 2026-12-31 (`VENDORED.md`), so vkro's recorder plays by the
//! same rules. The documents named as `docs/…` here are Dexter's. A [`Store`]'s failures are words, not an
//! `io::Error`: they're what the person at the deck is told, as they stand.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use rec_log::Log;
use rec_protocol::{
    ClientId, Command, Engine, Health, LogLine, MARK_NEAR_S, MAX_CLIENTS, MIX_MAX_DB, MIX_OFF_DB,
    MIX_OUT_MAX_DB, MixInfo, MixStrip, Mode, OutStrip, Pass, PlayedFrom, Pre, Punch, ReelState, Refusal,
    Role, Selected, State, SurfaceFocus, TakeInfo, Target, Then, Track, WIND_SOUND, WindingTo, clean_note,
    mark_near, mark_targets, mix_ports,
};

/// What a track carries during one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Silent,
    /// Armed, not punched in: show the input (to set levels, or rehearse a punch).
    Input,
    /// Rolling and not armed: play back what's recorded.
    Tape,
    /// Punched in: record the input into the take, and show it.
    Record,
    /// Winding: the tape goes by, shown on the meter and not heard ([`Audio::wound`] says how far).
    Wind,
}

impl Source {
    /// What a track carrying this is played from, as the state says it. Winding, the tape is only
    /// shown, and an armed track's input is still heard.
    fn played_from(self, armed: bool) -> PlayedFrom {
        match self {
            Source::Input | Source::Record => PlayedFrom::Input,
            Source::Wind if armed => PlayedFrom::Input,
            Source::Tape => PlayedFrom::Tape,
            Source::Silent | Source::Wind => PlayedFrom::Silent,
        }
    }
}

/// The backend that moves audio. The deck calls it with its lock held, so a backend needs no
/// locking of its own for these calls.
pub trait Audio: Send {
    /// Runs one block of frames positions of take (its ID) from pos, with one Source per track,
    /// and fills peaks with each track's peak in dBFS.
    fn process(&mut self, take: u32, pos: i64, frames: usize, src: &[Source], peaks: &mut [f64]);
    /// The space left for recording, in bytes.
    fn disk_free(&self) -> i64;
    /// What one track uses on disk per second recorded.
    fn bytes_per_track_second(&self) -> i64;
    /// The backend's side of whether recording is sound.
    fn health(&self) -> Health;
    /// Which tracks are muted: out of what's played, never out of what's recorded.
    fn set_muted(&mut self, _muted: &[bool]) {}
    /// Which tracks have their polarity flipped: played inverted (the mixes and the direct
    /// outs), never recorded so.
    fn set_flipped(&mut self, _flipped: &[bool]) {}
    /// A track's gains in mix `mix`, left and right, from its level and pan ([`mix_gains`]).
    fn set_mix_gains(&mut self, _mix: usize, _track: usize, _left: f32, _right: f32) {}
    /// A mix's output level, dB ([`MIX_OFF_DB`] and below: off), after MIX LEVEL.
    fn set_mix_out(&mut self, _mix: usize, _db: f64) {}
    /// SOLO: the tracks the control room's mix (`control`) hears alone; none soloed, all of them.
    fn set_soloed(&mut self, _control: usize, _soloed: &[bool]) {}
    /// MONO: the control room's mix (`control`) summed to mono, or not.
    fn set_mono(&mut self, _control: usize, _on: bool) {}
    /// The tracks heard from their inputs (armed, on Input or Record), whenever that changes:
    /// on a Focusrite, the interface's mixer hears them (`docs/monitor.md`).
    fn set_live(&mut self, _live: &[bool]) {}
    /// CLR CLIP: the backend's latched clips too (MIX CLIP).
    fn clear_clips(&mut self) {}
    /// Each mix's peak in dBFS since the last call, what goes out (after its output level),
    /// into peaks (one a mix): whether the backend measures them. One that doesn't (the
    /// simulation, which plays no samples) leaves the deck to work them out from the tracks'.
    fn mix_peaks(&mut self, _peaks: &mut [f64]) -> bool {
        false
    }
    /// Before a block in which an auto punch-in starts or ends: the part of it, in take
    /// positions, that the tracks in Record record. The backend starts and ends its recording
    /// there, at the frame, rather than at the block's edges. For the next `process` only.
    fn record_span(&mut self, _from: i64, _until: i64) {}
    /// After a block with tracks on [`Source::Wind`]: how far take went by in it, forwards or back.
    /// The next `process` gives the peaks of what's gone by, as far as it's been read.
    fn wound(&mut self, _take: u32, _from: i64, _to: i64) {}
    /// After every block: how fast the tape wound in it, times play speed, under 0 on REW; 0 when it didn't.
    fn winding(&mut self, _speed: f64) {}
    /// A stretch of take as it plays back, to find the quiet in (TRIM, `docs/trim.md`): each of
    /// tracks (0-based), frames from pos. None: it can't be read.
    fn read_back(
        &mut self,
        _take: u32,
        _tracks: &[usize],
        _pos: i64,
        _frames: usize,
    ) -> Option<Vec<Vec<f32>>> {
        None
    }
}

/// A track's gains in a mix, left and right, from its level and pan: off at and below
/// [`MIX_OFF_DB`]; constant power, so the middle is −3 dB a side and hard left is the level on
/// the left alone.
pub fn mix_gains(s: MixStrip) -> (f32, f32) {
    if s.db <= MIX_OFF_DB {
        return (0.0, 0.0);
    }
    let g = 10f64.powf(s.db / 20.0);
    let pan = s.pan.clamp(-1.0, 1.0);
    // Hard to a side is exactly silent on the other, not a rounding crumb.
    if pan == -1.0 || pan == 1.0 {
        return if pan < 0.0 { (g as f32, 0.0) } else { (0.0, g as f32) };
    }
    let a = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
    ((g * a.cos()) as f32, (g * a.sin()) as f32)
}

/// Each mix's peak worked out from its tracks' (a backend that measures none: the simulation):
/// each track on tape at its louder side's gain, summed as unrelated sources (by their power),
/// then the mix's output level. SOLO counts in the control room's; MONO and MIX LEVEL don't.
fn estimate_mix_peaks(
    mixes: &[Mix],
    peaks: &[f64],
    src: &[Source],
    muted: &[bool],
    soloed: &[bool],
    out: &mut [f64],
) {
    let any_solo = soloed.iter().any(|&s| s);
    for (m, o) in mixes.iter().zip(out.iter_mut()) {
        let mut power = 0.0;
        for (i, (&db, s)) in peaks.iter().zip(&m.strips).enumerate() {
            let heard =
                src.get(i) == Some(&Source::Tape) && !muted[i] && !(m.control && any_solo && !soloed[i]);
            if heard && db > SILENCE_DB {
                let (l, r) = mix_gains(*s);
                let a = 10f64.powf(db / 20.0) * l.max(r) as f64;
                power += a * a;
            }
        }
        *o = if power > 0.0 && m.out_db > MIX_OFF_DB {
            (10.0 * power.log10() + m.out_db).max(SILENCE_DB)
        } else {
            SILENCE_DB
        };
    }
}

/// A monitor mix as the deck keeps it.
#[derive(Clone, Debug)]
struct Mix {
    name: String,
    control: bool,
    ports: Vec<String>,
    strips: Vec<MixStrip>,
    /// Its output level, dB (`docs/monitor-page.md`).
    out_db: f64,
}

/// TRIM's quiet (`docs/trim.md`): how far either side of the mark to look, the window the level
/// is measured over, and how far above the quietest window still counts as quiet (a power
/// ratio: 6 dB). Below this range between the loudest and the quietest (20 dB) there's no gap
/// to find, and the mark stays.
const QUIET_SPAN_MS: i64 = 250;
const QUIET_WINDOW_MS: i64 = 20;
const QUIET_WITHIN: f64 = 4.0;
const QUIET_RANGE: f64 = 100.0;

/// Where the quiet is near mark, in samples read from start (their power summed over the
/// tracks): the middle of the quiet stretch nearest the mark, or the mark itself when it's in one
/// already or there's no gap. Windows are centred from a to b, every hop.
fn quiet_near(power: &[f64], start: i64, mark: i64, a: i64, b: i64, win: i64, hop: i64) -> i64 {
    let mut sum = vec![0.0; power.len() + 1];
    for (i, p) in power.iter().enumerate() {
        sum[i + 1] = sum[i] + p;
    }
    let n = power.len() as i64;
    let level = |c: i64| {
        let (x, y) = ((c - win / 2 - start).clamp(0, n), (c + win / 2 - start).clamp(0, n));
        if y > x { (sum[y as usize] - sum[x as usize]) / (y - x) as f64 } else { 0.0 }
    };
    let centres: Vec<i64> = (0..).map(|k| a + k * hop).take_while(|&c| c <= b).collect();
    let levels: Vec<f64> = centres.iter().map(|&c| level(c)).collect();
    let (lo, hi) = levels.iter().fold((f64::MAX, 0.0f64), |(l, h), &v| (l.min(v), h.max(v)));
    let floor = 1e-10; // -100 dBFS
    if centres.is_empty() || hi < (lo * QUIET_RANGE).max(floor) {
        return mark;
    }
    let quiet = |i: usize| levels[i] <= (lo * QUIET_WITHIN).max(floor);
    // The quiet stretches, as (first centre, last centre); the nearest to the mark wins.
    let mut best: Option<(i64, i64, i64)> = None; // distance, first, last
    let mut i = 0;
    while i < centres.len() {
        if !quiet(i) {
            i += 1;
            continue;
        }
        let first = i;
        while i + 1 < centres.len() && quiet(i + 1) {
            i += 1;
        }
        let (f, l) = (centres[first], centres[i]);
        let d = if mark < f {
            f - mark
        } else if mark > l {
            mark - l
        } else {
            0
        };
        if best.is_none_or(|(bd, ..)| d < bd) {
            best = Some((d, f, l));
        }
        i += 1;
    }
    match best {
        Some((0, ..)) | None => mark,
        Some((_, f, l)) => (f + l) / 2,
    }
}

/// An auto punch-in pass under way.
#[derive(Clone, Copy, Debug)]
struct Run {
    in_: i64,
    /// None: the end of the recording, so it records until STOP.
    out: Option<i64>,
    rehearse: bool,
    phase: Phase,
}

/// Where a pass is. After the out-point it goes on until the transport stops or moves, so the
/// armed tracks keep playing from tape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    PreRoll,
    In,
    After,
}

/// Where auto punch-in takes its points from the counter: on a mark, that one and the next;
/// between marks, the ones either side (zero before the first; the end after the last).
fn punch_points(marks: &[i64], pos: i64, rate: u32) -> (i64, Option<i64>) {
    let in_ = mark_near(marks, pos, rate)
        .unwrap_or_else(|| marks.iter().rev().find(|&&m| m <= pos).copied().unwrap_or(0));
    (in_, marks.iter().copied().find(|&m| m > in_))
}

/// Saves what the deck decides about takes, apart from the audio. A failure is shown to the
/// user as the command's refusal.
pub trait Store: Send {
    fn mark(&mut self, take: u32, pos: i64) -> Result<(), String>;
    /// Removes the mark at pos, one the deck has.
    fn unmark(&mut self, take: u32, pos: i64) -> Result<(), String>;
    /// The note on the mark at pos (`docs/screen.md`), as [`clean_note`] made it; empty
    /// removes it. A store that keeps no takes keeps no notes either.
    fn note(&mut self, _take: u32, _pos: i64, _note: &str) -> Result<(), String> {
        Ok(())
    }
    /// A track starts to record on take, where none was: what's recorded from now on, until the
    /// next, is one pass, which [`Store::revert`] can take back.
    fn pass(&mut self, _take: u32) {}
    /// Which reel take is on (`docs/reel.md`), to be kept once there's something in the take.
    fn on_reel(&mut self, _take: u32, _reel: u32) {}
    /// Takes back take's last pass (`docs/revert.md`): its files stay on the disk, out of the
    /// take.
    fn revert(&mut self, _take: u32) -> Result<Reverted, String> {
        Err("recordings aren't kept here".into())
    }
}

/// What [`Store::revert`] took back, and the take as it is now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reverted {
    /// The files left out, by name.
    pub files: Vec<String>,
    /// The take's length now.
    pub length: i64,
    /// The tracks with audio on them now, by the engine's track ([`Take::recorded`]).
    pub recorded: Vec<bool>,
}

/// The positions set in v.
fn on_list(v: &[bool]) -> Vec<usize> {
    v.iter().enumerate().filter(|(_, on)| **on).map(|(i, _)| i).collect()
}

/// What the deck keeps about a take: its number, how long it is, and its marks. The audio
/// itself belongs to the backend.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Take {
    /// The take's number; 0 in [`Config::takes`] means the next one.
    pub id: u32,
    /// Positions recorded, from 0.
    pub length: i64,
    /// Positions, sorted.
    pub marks: Vec<i64>,
    /// The marks' notes, by position; none empty.
    pub notes: BTreeMap<i64, String>,
    /// Why the take can't be loaded (e.g. another sample rate), or empty.
    pub refuse: String,
    /// Some of it was placed by JACK's figures alone, whose extra latency this was (the red
    /// `LAT`, `docs/kiosk.md`); empty when not.
    pub lat: String,
    /// The tracks with audio on them, by the engine's track (true: some); shorter than the
    /// track count leaves the rest empty.
    pub recorded: Vec<bool>,
    /// The reel it's on (`docs/reel.md`), from 1; 0 where the deck has none.
    pub reel: u32,
    /// Its last recording can be reverted: it was made since the engine started, into a take
    /// kept by a [`Store`], and hasn't been reverted.
    pub revert: bool,
}

impl Take {
    /// Whether track i has audio on it.
    pub fn has_audio(&self, i: usize) -> bool {
        self.recorded.get(i).copied().unwrap_or(false)
    }

    /// Whether nothing is on it, not even a mark.
    fn is_blank(&self) -> bool {
        self.length == 0 && self.marks.is_empty() && self.refuse.is_empty() && !self.recorded.contains(&true)
    }

    fn set_recorded(&mut self, i: usize) {
        if self.recorded.len() <= i {
            self.recorded.resize(i + 1, false);
        }
        self.recorded[i] = true;
    }
}

/// How REW and FF gather speed, like a tape machine's reels: they start at `start_speed`
/// (× play speed), stay there `start_seconds`, then ramp up over `ramp_seconds` to `top_speed`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wind {
    pub start_speed: f64,
    pub start_seconds: f64,
    pub ramp_seconds: f64,
    pub top_speed: f64,
    /// The whir's level, dBFS; [`MIX_OFF_DB`] and below: off. The backend's to make.
    pub sound: f64,
}

impl Default for Wind {
    fn default() -> Wind {
        Wind { start_speed: 1.0, start_seconds: 2.0, ramp_seconds: 5.0, top_speed: 8.0, sound: MIX_OFF_DB }
    }
}

impl Wind {
    /// The wind a client asks for, if it makes sense: speeds above 0 with the top at least the
    /// start, and seconds 0 or more (as the user's settings are checked).
    pub fn checked(w: rec_protocol::WindSettings) -> Result<Wind, Refusal> {
        let ok = w.start_speed > 0.0
            && w.top_speed >= w.start_speed
            && w.start_seconds >= 0.0
            && w.ramp_seconds >= 0.0
            && w.top_speed.is_finite()
            && w.start_seconds.is_finite()
            && w.ramp_seconds.is_finite();
        if !ok {
            return Err(Refusal::Other(
                "wind: speeds above 0 with the top at least the start, and seconds 0 or more".into(),
            ));
        }
        let off = w.sound <= MIX_OFF_DB && w.sound.is_finite();
        if !off && !WIND_SOUND.contains(&w.sound) {
            return Err(Refusal::Other("wind: its sound is off, or -60 to -20 dBFS".into()));
        }
        Ok(Wind {
            start_speed: w.start_speed,
            start_seconds: w.start_seconds,
            ramp_seconds: w.ramp_seconds,
            top_speed: w.top_speed,
            sound: if off { MIX_OFF_DB } else { w.sound },
        })
    }

    /// The winding speed after t seconds of winding.
    fn speed(&self, t: f64) -> f64 {
        if t < self.start_seconds {
            self.start_speed
        } else if self.ramp_seconds <= 0.0 || t >= self.start_seconds + self.ramp_seconds {
            self.top_speed
        } else {
            self.start_speed
                + (self.top_speed - self.start_speed) * (t - self.start_seconds) / self.ramp_seconds
        }
    }
}

/// How a jump to a mark, zero or the end winds there (`docs/locate.md`): about `near` seconds for
/// a near one, longer the further it is, and never over `far`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Locate {
    pub near: f64,
    pub far: f64,
}

impl Locate {
    /// How far off a jump is, in seconds of tape, when its time is halfway from near to far.
    const HALFWAY_S: f64 = 120.0;

    /// The seconds a jump of d seconds of tape takes: never slower than PLAY would get there.
    fn seconds(&self, d: f64) -> f64 {
        (self.far - (self.far - self.near) / (1.0 + d / Self::HALFWAY_S)).min(d)
    }
}

/// A locate on its way.
#[derive(Clone, Copy, Debug)]
struct Going {
    from: i64,
    to: i64,
    /// PLAY on arrival; else STOP.
    play: bool,
    /// Frames gone by of the `total` it takes.
    gone: i64,
    total: i64,
}

impl Going {
    /// Where the tape is: it gathers speed and brakes, as reels do.
    fn pos(&self) -> i64 {
        if self.gone >= self.total {
            return self.to;
        }
        let u = self.gone as f64 / self.total as f64;
        self.from + ((self.to - self.from) as f64 * u * u * (3.0 - 2.0 * u)) as i64
    }
}

/// Sets up a deck.
pub struct Config {
    /// What the mixes' ports are named for (`dexter:monitor_L`), until [`Deck::set_mixes`] names
    /// them: the backend's own client.
    pub client: String,
    /// The track count, 1–64.
    pub tracks: usize,
    /// Positions (frames) per second.
    pub rate: u32,
    /// The longest take.
    pub max_take: Duration,
    /// Takes already on disk, by number; empty starts with an empty take 1.
    pub takes: Vec<Take>,
    /// The take to start on; 0 (or one that isn't there) is the first.
    pub current: u32,
    /// The number of the next new take; 0 (or one a take has) is after the highest take. A
    /// project's trashed takes' numbers are never used again, though they aren't in `takes`.
    pub next_id: u32,
    /// SAFE starts on.
    pub safe: bool,
    /// None keeps marks in memory only.
    pub store: Option<Box<dyn Store>>,
    pub log: Option<Arc<Log>>,
    pub wind: Wind,
    /// Jumps wind; None: they're at once.
    pub locate: Option<Locate>,
    /// Each reel's length, in positions (`docs/reel.md`); None: there are no reels.
    pub reel: Option<i64>,
    /// The takes in the trash: they stay on their reels until it's emptied.
    pub trashed: Vec<OnReel>,
}

/// A take in the trash, as its reel has it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnReel {
    pub take: u32,
    pub reel: u32,
    pub length: i64,
}

/// Bytes of recording on a reel, for a machine of 8 tracks: a DVD's, as WAV (`docs/reel.md`).
pub const REEL_BYTES: f64 = 3.8e9;

/// A reel's length in frames at rate: what [`REEL_BYTES`] holds of 8 tracks of 24-bit, in whole
/// minutes (one short of a minute by under 0.1 counts): 55 at 48 kHz, 30 at 88.2, 27 at 96.
pub fn reel_length(rate: u32) -> i64 {
    let minutes = (REEL_BYTES / (8.0 * 3.0 * rate as f64) / 60.0 + 0.1).floor();
    minutes as i64 * 60 * rate as i64
}

/// A recording says so when this much of the reel is left, in seconds.
const REEL_WARNINGS: [i64; 2] = [300, 60];

impl Default for Config {
    fn default() -> Config {
        Config {
            client: "dexter".into(),
            tracks: 1,
            rate: 48000,
            max_take: Duration::from_secs(24 * 3600),
            takes: Vec::new(),
            current: 0,
            next_id: 0,
            safe: false,
            store: None,
            log: None,
            wind: Wind::default(),
            locate: None,
            reel: None,
            trashed: Vec::new(),
        }
    }
}

/// A peak this high is a clip: converters top out just under full scale.
const CLIP_DB: f64 = -0.1;
pub const SILENCE_DB: f64 = -120.0;

/// The deck over an audio backend. Something outside it (the backend's clock) calls
/// [`Deck::advance`] or [`Deck::advance_at`] as audio time passes.
pub struct Deck<A> {
    inner: Mutex<Inner<A>>,
}

struct Inner<A> {
    rate: u32,
    max_take: Duration,
    store: Option<Box<dyn Store>>,
    log: Option<Arc<Log>>,
    wind: Wind,
    locate: Option<Locate>,
    /// Each reel's length; None: no reels.
    reel: Option<i64>,
    /// The takes in the trash, still on their reels.
    trashed: Vec<OnReel>,
    audio: A,
    mode: Mode,
    /// The transport position.
    pos: i64,
    /// A command moved the position (locate, RTZ) since the last block: on the callback's clock,
    /// that block was played at the old position, and mustn't take the counter back there.
    jumped: bool,
    /// Whether a recording has begun that hasn't ended: a track is recording, since REC engaged.
    recording: bool,
    safe: bool,
    armed: Vec<bool>,
    muted: Vec<bool>,
    /// Tracks played with their polarity flipped.
    flipped: Vec<bool>,
    clipped: Vec<bool>,
    /// The tracks ArmAll off and MuteAll off last put away, for Rearm and Remute.
    arm_memory: Vec<usize>,
    mute_memory: Vec<usize>,
    /// The arms and the mutes are a selection made by hand (not ARM ALL's or MUTE ALL's): only
    /// such a selection is worth remembering.
    arms_by_hand: bool,
    mutes_by_hand: bool,
    /// Auto input: armed tracks play from tape while rolling, outside REC. On to begin with.
    auto_input: bool,
    /// The connected clients, each with the peaks since its last state.
    clients: Vec<Option<Client>>,
    /// The track a control surface is on, and the client that said so; and the mix its fader
    /// plays, and the interface input it's on, as that client said.
    surface: Option<(ClientId, usize)>,
    surface_at: Option<(ClientId, Option<u32>, Option<String>)>,
    /// The client whose control surface is open (plugged in, its port held).
    surface_open: Option<ClientId>,
    /// The track a page's cursor last went to ([`Command::SelectTrack`]).
    selected: Option<Selected>,
    /// The monitor mixes, the tracks soloed, MONO, and a count of their changes.
    mixes: Vec<Mix>,
    soloed: Vec<bool>,
    mono: bool,
    mix_changes: u64,
    /// Moves whenever a track is renamed ([`State::names`]).
    name_changes: u64,
    src: Vec<Source>,
    /// The tracks on Input or Record, as last told to the backend.
    live: Vec<bool>,
    peaks: Vec<f64>,
    mix_peaks: Vec<f64>,
    takes: Vec<Take>,
    /// An index into takes.
    cur: usize,
    /// The next NewTake's number.
    next_id: u32,
    /// Auto punch-in: PRE, the points it froze, rehearse, and the pass under way.
    pre: Pre,
    frozen: Option<(i64, Option<i64>)>,
    rehearse: bool,
    run: Option<Run>,
    /// A TRIM audition playing: the mark it plays from, and where it goes back to it.
    audition: Option<(i64, i64)>,
    /// Frames wound since REW or FF started.
    wound: i64,
    /// The fraction of a frame not yet wound.
    wind_rem: f64,
    /// A locate winding: the mode is FF or REW meanwhile.
    going: Option<Going>,
}

impl<A: Audio> Deck<A> {
    /// A deck at its current take, stopped at zero.
    pub fn new(cfg: Config, audio: A) -> Deck<A> {
        let n = cfg.tracks;
        let mut next_id = cfg.next_id.max(1);
        let mut takes = Vec::new();
        let mut cur = 0;
        for mut t in cfg.takes {
            if t.id == 0 {
                t.id = next_id;
            }
            next_id = next_id.max(t.id + 1);
            if t.id == cfg.current {
                cur = takes.len();
            }
            takes.push(t);
        }
        if takes.is_empty() {
            takes.push(Take { id: next_id, ..Take::default() });
            next_id += 1;
        }
        if cfg.reel.is_some() {
            // Takes in memory, and the demo's, start on the first reel.
            takes.iter_mut().filter(|t| t.reel == 0).for_each(|t| t.reel = 1);
        }
        Deck {
            inner: Mutex::new(Inner {
                rate: cfg.rate,
                max_take: cfg.max_take,
                store: cfg.store,
                log: cfg.log,
                wind: cfg.wind,
                locate: cfg.locate,
                reel: cfg.reel,
                trashed: cfg.trashed,
                audio,
                mode: Mode::Stop,
                pos: 0,
                jumped: false,
                safe: cfg.safe,
                armed: vec![false; n],
                muted: vec![false; n],
                flipped: vec![false; n],
                clipped: vec![false; n],
                arm_memory: Vec::new(),
                mute_memory: Vec::new(),
                arms_by_hand: true,
                mutes_by_hand: true,
                auto_input: true,
                clients: vec![None; MAX_CLIENTS],
                surface: None,
                surface_at: None,
                surface_open: None,
                selected: None,
                mixes: vec![Mix {
                    name: "CONTROL ROOM".into(),
                    control: true,
                    ports: mix_ports(0).map(|p| format!("{}:{p}", cfg.client)).to_vec(),
                    strips: vec![MixStrip::default(); n],
                    out_db: 0.0,
                }],
                soloed: vec![false; n],
                mono: false,
                mix_changes: 0,
                name_changes: 0,
                src: vec![Source::Silent; n],
                live: vec![false; n],
                peaks: vec![0.0; n],
                mix_peaks: Vec::new(),
                takes,
                cur,
                next_id,
                pre: Pre::Off,
                frozen: None,
                rehearse: false,
                recording: false,
                run: None,
                audition: None,
                wound: 0,
                wind_rem: 0.0,
                going: None,
            }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Inner<A>> {
        // A panic while holding the lock mustn't take the deck with it: its state is plain data.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Processes one block of frames positions, keeping the transport's time itself: for a
    /// backend without a clock of its own (the simulation).
    pub fn advance(&self, frames: usize) {
        self.lock().step(frames as i64, false, false, 0);
    }

    /// Processes one block of frames for a backend whose audio callback keeps the transport's
    /// time while rolling, so that what's played and what's recorded share one timeline.
    /// `clocked` means the callback rolled at take position q in this block; while the deck rolls
    /// but the block isn't clocked, the callback is cueing and the position waits. Stopped or
    /// shuttling, the deck keeps its own time and q is ignored.
    pub fn advance_at(&self, frames: usize, clocked: bool, q: i64) {
        self.lock().step(frames as i64, true, clocked, q);
    }

    /// The transport's mode, without taking a state (which would reset a client's peaks).
    pub fn mode(&self) -> Mode {
        self.lock().mode
    }

    /// Take id is at least length long now, with audio on tracks (the engine's): it was written
    /// into other than by recording (an import).
    pub fn take_grew(&self, id: u32, length: i64, tracks: &[usize]) {
        let mut d = self.lock();
        if let Some(t) = d.takes.iter_mut().find(|t| t.id == id) {
            t.length = t.length.max(length);
            for &i in tracks {
                t.set_recorded(i);
            }
            t.revert = false; // the recording is no longer the last thing done to the take
        }
    }

    /// Takes ids out of the take list, for the trash (`docs/utility.md`): only while stopped,
    /// and never the loaded take. Returns them, for [`Deck::add_takes`] if they come back.
    pub fn drop_takes(&self, ids: &[u32]) -> Result<Vec<Take>, Refusal> {
        let mut d = self.lock();
        if d.mode != Mode::Stop {
            return Err(Refusal::Rolling);
        }
        if !ids.iter().all(|id| d.takes.iter().any(|t| t.id == *id)) {
            return Err(Refusal::NoTake);
        }
        let loaded = d.takes[d.cur].id;
        if ids.contains(&loaded) {
            return Err(Refusal::LoadedTake);
        }
        let (gone, kept): (Vec<Take>, Vec<Take>) =
            std::mem::take(&mut d.takes).into_iter().partition(|t| ids.contains(&t.id));
        d.takes = kept;
        d.trashed.extend(gone.iter().map(|t| OnReel { take: t.id, reel: t.reel, length: t.length }));
        d.cur = d.takes.iter().position(|t| t.id == loaded).unwrap_or(0);
        Ok(gone)
    }

    /// Puts takes back into the take list, in order by number (a take already there is left
    /// as it is). The loaded take stays loaded.
    pub fn add_takes(&self, takes: Vec<Take>) {
        let mut d = self.lock();
        let loaded = d.takes[d.cur].id;
        for t in takes {
            if d.takes.iter().any(|k| k.id == t.id) {
                continue;
            }
            d.next_id = d.next_id.max(t.id + 1);
            d.trashed.retain(|g| g.take != t.id);
            let at = d.takes.iter().position(|k| k.id > t.id).unwrap_or(d.takes.len());
            d.takes.insert(at, t);
        }
        d.cur = d.takes.iter().position(|t| t.id == loaded).unwrap_or(0);
    }

    /// The takes deleted from the trash: their tape is free again.
    pub fn trash_emptied(&self, ids: &[u32]) {
        self.lock().trashed.retain(|g| !ids.contains(&g.take));
    }

    /// How long an import can be, in positions, onto the loaded take or a new one: to the reel's
    /// end. None: no reels.
    pub fn import_room(&self, new_take: bool) -> Result<Option<i64>, Refusal> {
        let d = self.lock();
        let room = if new_take { d.reel_left().map(|l| l.max(0)) } else { d.tape_end() };
        if room == Some(0) { Err(Refusal::ReelFull) } else { Ok(room) }
    }

    /// Sets how REW and FF gather speed, from the next wind.
    pub fn set_wind(&self, w: Wind) {
        self.lock().wind = w;
    }

    /// Runs f on the backend, with the deck's lock held.
    pub fn with_audio<R>(&self, f: impl FnOnce(&mut A) -> R) -> R {
        f(&mut self.lock().audio)
    }

    /// Auto input ([`Command::AutoInput`]).
    /// Something in the mixes changed outside the deck (an interface's input's level): clients
    /// showing them ask for them again.
    pub fn touch_mixes(&self) {
        self.lock().mix_changes += 1;
    }

    /// A track was renamed outside the deck (the names are kept with the project): clients
    /// showing them ask for them again.
    pub fn touch_names(&self) {
        self.lock().name_changes += 1;
    }

    pub fn auto_input(&self) -> bool {
        self.lock().auto_input
    }

    /// Sets the monitor mixes (name, the control room's or not), each with every track at the
    /// level and pan in strips, its ports named for client (`dexter`), and gives the backend
    /// their gains.
    pub fn set_mixes(&self, client: &str, mixes: &[(String, bool)], strips: &[MixStrip]) {
        let mut d = self.lock();
        let n = d.armed.len();
        let mut strips = strips.to_vec();
        strips.resize(n, MixStrip::default());
        d.mixes = (mixes.iter().enumerate())
            .map(|(k, (name, control))| Mix {
                name: name.clone(),
                control: *control,
                ports: mix_ports(k).map(|p| format!("{client}:{p}")).to_vec(),
                strips: strips.clone(),
                out_db: 0.0,
            })
            .collect();
        for k in 0..d.mixes.len() {
            for (i, &s) in strips.iter().enumerate() {
                let (l, r) = mix_gains(s);
                d.audio.set_mix_gains(k, i, l, r);
            }
            d.audio.set_mix_out(k, 0.0);
        }
        let (control, mono) = (d.control(), d.mono);
        d.audio.set_mono(control, mono);
        d.mix_changes += 1;
    }

    /// The tracks muted, and those Remute would mute: for keeping them across engine starts.
    pub fn mutes(&self) -> (Vec<bool>, Vec<usize>) {
        let d = self.lock();
        (d.muted.clone(), d.mute_memory.clone())
    }

    /// What Remute brings back, as it was kept from an earlier engine (tracks beyond the deck's
    /// are dropped).
    pub fn remember_mutes(&self, tracks: Vec<usize>) {
        let mut d = self.lock();
        let n = d.muted.len();
        d.mute_memory = tracks.into_iter().filter(|&i| i < n).collect();
    }
}

impl<A: Audio> Engine for Deck<A> {
    fn connect(&self, role: Role) -> Result<ClientId, Refusal> {
        let mut d = self.lock();
        let n = d.armed.len();
        let id = d.clients.iter().position(Option::is_none).ok_or(Refusal::Busy)?;
        d.clients[id] = Some(Client { role, peaks: vec![SILENCE_DB as f32; n], mix_peaks: Vec::new() });
        Ok(id)
    }

    fn set_role(&self, id: ClientId, role: Role) {
        if let Some(c) = self.lock().clients.get_mut(id).and_then(Option::as_mut) {
            c.role = role;
        }
    }

    fn disconnect(&self, id: ClientId) {
        let mut d = self.lock();
        if let Some(c) = d.clients.get_mut(id) {
            *c = None;
        }
        if d.surface_at.as_ref().is_some_and(|(by, ..)| *by == id) {
            d.surface_at = None;
        }
        if d.surface.is_some_and(|(by, _)| by == id) {
            d.surface = None;
        }
        if d.surface_open == Some(id) {
            d.surface_open = None;
        }
    }

    fn mixes(&self) -> Result<Vec<MixInfo>, Refusal> {
        let d = self.lock();
        Ok(d.mixes
            .iter()
            .map(|m| MixInfo {
                name: m.name.clone(),
                control: m.control,
                ports: m.ports.clone(),
                tracks: m.strips.clone(),
                outs: vec![OutStrip { name: m.name.clone(), db: m.out_db, knob: false }],
                ..MixInfo::default()
            })
            .collect())
    }

    fn surface_track(&self, id: ClientId, focus: SurfaceFocus) -> Result<(), Refusal> {
        let mut d = self.lock();
        if focus.open {
            d.surface_open = Some(id);
        } else if d.surface_open == Some(id) {
            d.surface_open = None;
        }
        let track = focus.track.map(|t| d.track(t)).transpose()?;
        if focus.mix.is_some_and(|k| k as usize >= d.mixes.len()) {
            return Err(Refusal::NoMix);
        }
        d.surface = track.map(|t| (id, t));
        d.surface_at = (focus.mix.is_some() || focus.input.is_some()).then_some((id, focus.mix, focus.input));
        Ok(())
    }

    fn state(&self, id: ClientId) -> State {
        self.lock().state(id)
    }

    fn takes(&self) -> Vec<TakeInfo> {
        let d = self.lock();
        d.takes
            .iter()
            .map(|t| TakeInfo {
                id: t.id,
                length: t.length,
                marks: t.marks.len() as u32,
                reel: d.reel.map(|_| t.reel),
                lat: t.lat.clone(),
            })
            .collect()
    }

    fn command(&self, c: Command) -> Result<(), Refusal> {
        self.lock().command(c)
    }

    fn log_since(&self, after: u64) -> (Vec<LogLine>, u64) {
        let Some(log) = self.lock().log.clone() else { return (Vec::new(), 0) };
        let (lines, last) = log.since(after);
        let lines = lines.into_iter().map(|l| LogLine { time: l.time, warn: l.warn, text: l.text }).collect();
        (lines, last)
    }

    fn note(&self, text: &str) {
        self.lock().log(text.to_string());
    }
}

/// A connected client.
#[derive(Clone)]
struct Client {
    role: Role,
    /// The peak since its last state, each track's and each mix's.
    peaks: Vec<f32>,
    mix_peaks: Vec<f32>,
}

impl<A: Audio> Inner<A> {
    fn log(&self, msg: String) {
        if let Some(l) = &self.log {
            l.print(msg);
        }
    }

    fn warn(&self, msg: String) {
        if let Some(l) = &self.log {
            l.warn(msg);
        }
    }

    fn max_pos(&self) -> i64 {
        (self.max_take.as_secs_f64() * self.rate as f64) as i64
    }

    /// The tape left on the loaded take's reel, after every take on it, those in the trash too;
    /// below 0 only for one from before reels that's longer than a reel. None: no reels.
    fn reel_left(&self) -> Option<i64> {
        let reel = self.takes[self.cur].reel;
        let used: i64 = self.takes.iter().filter(|t| t.reel == reel).map(|t| t.length).sum::<i64>()
            + self.trashed.iter().filter(|t| t.reel == reel).map(|t| t.length).sum::<i64>();
        Some(self.reel? - used)
    }

    /// Where the tape ends for the loaded take: its length and what's left on the reel after it,
    /// recorded on or not. A recording, PLAY and FF all stop there. None: no reels.
    fn tape_end(&self) -> Option<i64> {
        self.reel_left().map(|l| self.takes[self.cur].length + l.max(0))
    }

    /// Whether there's no tape to record on at pos. Over what's recorded there always is.
    fn no_tape(&self, pos: i64) -> bool {
        self.tape_end().is_some_and(|end| pos >= end)
    }

    /// Says a recording going from from to until has reached five minutes from where its tape ends,
    /// or one. One that starts nearer than that says nothing: the gauge does.
    fn reel_warning(&self, from: i64, until: i64) {
        let Some(end) = self.tape_end() else { return };
        let reel = self.takes[self.cur].reel;
        for s in REEL_WARNINGS {
            let at = s * self.rate as i64;
            if end - from > at && end - until <= at {
                self.warn(format!("reel {reel}: {} min left", s / 60));
            }
        }
    }

    /// What track i carries as the deck is now: what the next block is given, and what the state
    /// says it's played from.
    ///
    /// Auto input: during a pass, an armed track plays from tape outside the in-out window,
    /// as a tape deck's does, and is quiet inside it (the performer hears the input on the
    /// interface). Otherwise an armed track is on its input.
    /// Auto input on plain PLAY too, when it's set: an armed track plays from tape while
    /// rolling outside REC (REC records it; STOP puts it on its input).
    /// Winding goes as PLAY does, but the tape is only shown, and an armed track's input is
    /// still heard.
    fn source(&self, i: usize) -> Source {
        let armed = self.armed[i];
        let rolling = matches!(self.mode, Mode::Play | Mode::Rec);
        let winding = matches!(self.mode, Mode::Ff | Mode::Rew);
        let from_tape = self.run.map_or(self.auto_input, |r| r.phase != Phase::In);
        if self.mode == Mode::Rec && armed {
            Source::Record
        } else if armed && rolling && from_tape {
            Source::Tape
        } else if winding && (!armed || from_tape) {
            Source::Wind
        } else if armed {
            Source::Input // in every mode: an armed track is on its input
        } else if rolling {
            Source::Tape
        } else {
            Source::Silent
        }
    }

    fn step(&mut self, frames: i64, external: bool, clocked: bool, q: i64) {
        let rolling = matches!(self.mode, Mode::Play | Mode::Rec);
        // After a jump the position waits for the backend to cue it, as at a start.
        let jumped = std::mem::take(&mut self.jumped);
        let cueing = rolling && external && (!clocked || jumped);
        if rolling && external && clocked && !jumped {
            self.pos = q;
        }
        let take = self.takes[self.cur].id;

        // Auto punch-in: the pass reaches its in- and out-points at their frames.
        let (mut from, mut until) = (self.pos, self.pos + frames);
        let mut punch_out = false;
        if !rolling {
            self.run = None;
        }
        if let Some(mut r) = self.run.filter(|_| !cueing) {
            if r.phase == Phase::PreRoll && self.pos + frames > r.in_ {
                r.phase = Phase::In;
                let at = r.in_.max(self.pos);
                if r.rehearse {
                    self.log(format!("take{take:02}: rehearsal: in at {}", self.fmt_pos(at)));
                } else if self.safe || !self.armed.contains(&true) {
                    let why = if self.safe { "SAFE is on" } else { "no track is armed" };
                    self.warn(format!("take{take:02}: no auto punch-in at {}: {why}", self.fmt_pos(at)));
                    r.rehearse = true; // it runs on, recording nothing
                } else {
                    self.mode = Mode::Rec;
                    self.recording = false; // a recording of its own
                    from = at;
                    let (at, tracks) = (self.fmt_pos(at), self.armed_list());
                    self.log(format!("take{take:02}: auto punch-in at {at}, tracks {tracks}"));
                }
            }
            if let Some(out) = r.out
                && r.phase == Phase::In
                && self.pos + frames > out
            {
                if self.mode == Mode::Rec && !r.rehearse {
                    until = out.max(from);
                    punch_out = true;
                } else {
                    self.log(format!("take{take:02}: rehearsal: out at {}", self.fmt_pos(out)));
                }
                r.phase = Phase::After;
            }
            self.run = Some(r);
        }

        // The reel's end is the end: the recording stops at its last frame (Warren, 2026-12-26).
        let mut tape_out = false;
        if self.mode == Mode::Rec
            && !cueing
            && let Some(end) = self.tape_end().filter(|&end| until >= end)
        {
            (until, tape_out, punch_out) = (end.max(from), true, false);
        }

        let winding = matches!(self.mode, Mode::Ff | Mode::Rew);
        for i in 0..self.src.len() {
            self.src[i] = self.source(i);
        }
        let recording = self.src.contains(&Source::Record);
        // REVERT's recording begins with the first track to record, not with REC, so an empty REC
        // leaves the one before to take back, and a punch by hand is one by itself (Warren,
        // 2026-12-27). Before the audio, which may make its file in this block.
        if !recording {
            self.recording = false;
        } else if !self.recording && !cueing && until > from {
            self.recording = true;
            self.begin_pass();
        }
        let mut moved = false;
        for ((l, s), &armed) in self.live.iter_mut().zip(&self.src).zip(&self.armed) {
            let live = s.played_from(armed) == PlayedFrom::Input;
            moved |= std::mem::replace(l, live) != live;
        }
        if moved {
            self.audio.set_live(&self.live);
        }
        if (from, until) != (self.pos, self.pos + frames) {
            self.audio.record_span(from, until);
        }
        self.audio.process(take, self.pos, frames as usize, &self.src, &mut self.peaks);
        for (i, &v) in self.peaks.iter().enumerate() {
            for c in self.clients.iter_mut().flatten() {
                if v as f32 > c.peaks[i] {
                    c.peaks[i] = v as f32;
                }
            }
            // Only an input latches: what's on tape has clipped already, and latching it on every
            // pass would hide a real clip coming in.
            if v >= CLIP_DB && matches!(self.src[i], Source::Input | Source::Record) {
                self.clipped[i] = true;
            }
        }
        // What goes out of each mix: measured, or worked out from the tracks.
        self.mix_peaks.clear();
        self.mix_peaks.resize(self.mixes.len(), SILENCE_DB);
        if !self.audio.mix_peaks(&mut self.mix_peaks) {
            estimate_mix_peaks(
                &self.mixes,
                &self.peaks,
                &self.src,
                &self.muted,
                &self.soloed,
                &mut self.mix_peaks,
            );
        }
        for c in self.clients.iter_mut().flatten() {
            c.mix_peaks.resize(self.mix_peaks.len(), SILENCE_DB as f32);
            for (p, &v) in c.mix_peaks.iter_mut().zip(&self.mix_peaks) {
                *p = p.max(v as f32);
            }
        }

        let kept = self.store.is_some();
        let tk = &mut self.takes[self.cur];
        if recording && !cueing {
            if until > tk.length {
                tk.length = until;
            }
            for (i, s) in self.src.iter().enumerate() {
                if *s == Source::Record && until > from {
                    tk.set_recorded(i);
                    tk.revert = kept;
                }
            }
        }
        if recording && !cueing {
            self.reel_warning(from, until);
        }
        if punch_out {
            self.mode = Mode::Play; // rolling on
            self.log(format!("take{take:02}: auto punch-out at {}", self.fmt_pos(until)));
        }
        if tape_out {
            (self.pos, self.mode, self.jumped, self.run) = (until, Mode::Stop, true, None);
            let reel = self.takes[self.cur].reel;
            self.warn(format!("the end of reel {reel}: stopped at {}", self.fmt_pos(until)));
        }
        if self.mode == Mode::Rec && self.audio.disk_free() <= 0 {
            self.warn(format!("disk full: punched out at {}", self.fmt_pos(self.pos)));
            self.mode = Mode::Play;
        }

        let was = self.pos;
        match self.mode {
            Mode::Play | Mode::Rec if !cueing => {
                self.pos += frames;
                if self.pos >= self.max_pos() {
                    self.mode = Mode::Stop;
                }
                // Blank tape plays, silent, but a bare reel doesn't.
                if let Some(end) = self.tape_end().filter(|&end| self.pos >= end) {
                    (self.pos, self.mode, self.jumped) = (end, Mode::Stop, true);
                }
                // A TRIM audition over: back to its mark, stopped. It stops before a block that
                // would pass its end: on JACK the stop fades out over the next period, so up to
                // the mark, the fade runs through it rather than a period past it.
                if let Some((at, until)) = self.audition
                    && self.pos + frames > until
                {
                    (self.pos, self.mode, self.jumped, self.audition) = (at, Mode::Stop, true, None);
                }
            }
            Mode::Ff | Mode::Rew if self.going.is_some() => {
                if let Some(g) = &mut self.going {
                    g.gone += frames;
                    self.pos = g.pos();
                    if g.gone >= g.total {
                        self.mode = if g.play { Mode::Play } else { Mode::Stop };
                        (self.jumped, self.going) = (true, None);
                    }
                }
            }
            Mode::Ff => {
                self.pos += self.wind_by(frames);
                // Over the whole reel, recorded on or not (Warren, 2026-12-27).
                let end = self.tape_end().unwrap_or(self.takes[self.cur].length);
                if self.pos >= end {
                    (self.pos, self.mode) = (end, Mode::Stop);
                }
            }
            Mode::Rew => {
                self.pos -= self.wind_by(frames);
                if self.pos <= 0 {
                    (self.pos, self.mode) = (0, Mode::Stop);
                }
            }
            _ => {}
        }
        if self.src.contains(&Source::Wind) {
            self.audio.wound(take, was, self.pos);
        }
        // Not only where a meter shows it: every track may be armed and on its input.
        self.audio.winding(if winding { (self.pos - was) as f64 / frames.max(1) as f64 } else { 0.0 });
    }

    /// The control room's mix: SOLO and MONO are heard in it.
    fn control(&self) -> usize {
        self.mixes.iter().position(|m| m.control).unwrap_or(0)
    }

    /// How far a block of frames winds: the speed so far, times frames.
    fn wind_by(&mut self, frames: i64) -> i64 {
        let v = self.wind.speed(self.wound as f64 / self.rate as f64);
        self.wound += frames;
        self.wind_rem += v * frames as f64;
        let n = self.wind_rem as i64;
        self.wind_rem -= n as f64;
        n
    }

    /// The deck as client id sees it. It resets that client's peaks.
    fn state(&mut self, id: ClientId) -> State {
        let n = self.armed.len();
        let nm = self.mixes.len();
        let (peaks, mix_peaks) = match self.clients.get_mut(id).and_then(Option::as_mut) {
            Some(c) => (
                std::mem::replace(&mut c.peaks, vec![SILENCE_DB as f32; n]),
                std::mem::replace(&mut c.mix_peaks, vec![SILENCE_DB as f32; nm]),
            ),
            None => (vec![SILENCE_DB as f32; n], vec![SILENCE_DB as f32; nm]),
        };
        let mut mix_peaks = mix_peaks;
        mix_peaks.resize(nm, SILENCE_DB as f32);
        let tk = &self.takes[self.cur];
        let tracks = (0..n)
            .map(|i| Track {
                armed: self.armed[i],
                recording: self.mode == Mode::Rec && self.armed[i],
                peak_db: peaks[i],
                clipped: self.clipped[i],
                muted: self.muted[i],
                recorded: tk.has_audio(i),
                soloed: self.soloed[i],
                flipped: self.flipped[i],
                source: Some(self.source(i).played_from(self.armed[i])),
            })
            .collect();
        let reel = (self.reel.zip(self.reel_left())).map(|(length, left)| ReelState {
            number: tk.reel,
            length,
            left,
        });
        let free = self.audio.disk_free().max(0);
        let per_second = self.audio.bytes_per_track_second() * n as i64;
        State {
            mode: self.mode,
            position: self.pos,
            winding_to: self.going.map(|g| WindingTo { position: g.to, play: g.play }),
            reel,
            safe: self.safe,
            take: tk.id,
            take_count: self.takes.len() as u32,
            take_length: tk.length,
            marks: tk.marks.clone(),
            notes: if tk.notes.is_empty() {
                Vec::new()
            } else {
                tk.marks.iter().map(|m| tk.notes.get(m).cloned().unwrap_or_default()).collect()
            },
            mix_peaks,
            // The engine's, with the project: it fills them in.
            scenes: Default::default(),
            // The engine's, from the interface.
            talk: false,
            disk_left_s: if per_second > 0 { free / per_second } else { 0 },
            tracks,
            health: self.audio.health(),
            clients: self.clients.iter().flatten().map(|c| c.role).collect(),
            punch: self.punch(),
            patch: 0,
            export: None,
            import: None,
            arm_memory: self.arm_memory.len() as u32,
            mute_memory: self.mute_memory.len() as u32,
            auto_input: self.auto_input,
            revert: tk.revert,
            sync: None,
            interface: 0,
            surface_track: self.surface.map(|(_, t)| t as u32),
            surface_mix: self.surface_at.as_ref().and_then(|s| s.1),
            surface_input: self.surface_at.as_ref().and_then(|s| s.2.clone()),
            surface_open: self.surface_open.is_some(),
            selected: self.selected,
            mixes: self.mix_changes,
            names: self.name_changes,
            mono: self.mono,
        }
    }

    /// Begins the recording REVERT takes back once a frame of it is in (`docs/revert.md`). The one
    /// before can't be, any more.
    fn begin_pass(&mut self) {
        let tk = &mut self.takes[self.cur];
        tk.revert = false;
        if let Some(st) = &mut self.store {
            st.pass(tk.id);
        }
    }

    /// Auto punch-in as clients see it.
    fn punch(&self) -> Punch {
        let tk = &self.takes[self.cur];
        let (in_point, out_point) =
            self.frozen.unwrap_or_else(|| punch_points(&tk.marks, self.pos, self.rate));
        let ready = self.pre != Pre::Off
            && !self.safe
            && self.armed.contains(&true)
            && self.mode != Mode::Rec
            && (self.pre != Pre::Roll || self.pos < in_point);
        Punch {
            pre: self.pre,
            in_point,
            out_point,
            frozen: self.frozen.is_some(),
            ready,
            rehearse: self.rehearse,
            pass: match self.run.map(|r| r.phase) {
                Some(Phase::PreRoll) => Pass::PreRoll,
                Some(Phase::In) => Pass::In,
                _ => Pass::None,
            },
        }
    }

    /// A position as `h:mm:ss.t`.
    fn fmt_pos(&self, p: i64) -> String {
        let ms = (p as i128 * 1000 / self.rate as i128) as i64;
        let t = ms - ms % 100;
        format!("{}:{:02}:{:02}.{}", t / 3_600_000, t / 60_000 % 60, t / 1000 % 60, t / 100 % 10)
    }

    /// The armed tracks, 1-based, for the log.
    fn armed_list(&self) -> String {
        let l: Vec<String> =
            self.armed.iter().enumerate().filter(|(_, a)| **a).map(|(i, _)| (i + 1).to_string()).collect();
        if l.is_empty() { "none".into() } else { l.join(", ") }
    }

    /// TRIM's quiet near mark, between lo and hi: on the armed tracks, else the ones heard
    /// (unmuted), else them all. The mark itself if the take can't be read.
    fn quiet_near(&mut self, mark: i64, lo: i64, hi: i64) -> i64 {
        let rate = self.rate as i64;
        let (span, win, hop) =
            (QUIET_SPAN_MS * rate / 1000, QUIET_WINDOW_MS * rate / 1000, (rate / 1000).max(1));
        let (a, b) = ((mark - span).max(lo), (mark + span).min(hi));
        let start = (a - win / 2).max(0);
        let frames = (b + win / 2 - start).max(0) as usize;
        let mut tracks = on_list(&self.armed);
        if tracks.is_empty() {
            tracks = self.muted.iter().enumerate().filter(|(_, m)| !**m).map(|(i, _)| i).collect();
        }
        if tracks.is_empty() {
            tracks = (0..self.armed.len()).collect();
        }
        let take = self.takes[self.cur].id;
        let Some(bufs) = self.audio.read_back(take, &tracks, start, frames) else { return mark };
        let mut power = vec![0.0f64; frames];
        for b in &bufs {
            for (p, &x) in power.iter_mut().zip(b) {
                *p += x as f64 * x as f64;
            }
        }
        quiet_near(&power, start, mark, a, b, win, hop)
    }

    /// Carries out a command, enforcing the transport rules. Moving or stopping the transport
    /// ends an auto punch-in pass; a refused command doesn't.
    fn command(&mut self, c: Command) -> Result<(), Refusal> {
        let ends_pass = matches!(
            c,
            Command::Transport { .. }
                | Command::Rtz
                | Command::Locate { .. }
                | Command::Nudge { .. }
                | Command::Go { .. }
                | Command::NewTake
                | Command::NewReel
                | Command::LoadTake { .. }
        );
        let trim = matches!(c, Command::Trim { .. });
        let r = self.run_command(c);
        if r.is_ok() && (ends_pass || trim) {
            self.run = None;
        }
        // Whatever stopped or played the deck where it is ended a locate too.
        if !matches!(self.mode, Mode::Ff | Mode::Rew) {
            self.going = None;
        }
        // Anything but a mode-less command (an arm, a mute) ends a TRIM audition, and so does
        // the transport stopping by itself.
        if (r.is_ok() && ends_pass) || self.mode != Mode::Play {
            self.audition = None;
        }
        r
    }

    fn run_command(&mut self, c: Command) -> Result<(), Refusal> {
        let id = self.takes[self.cur].id;
        match c {
            Command::Arm { track, on } => {
                let i = self.track(track)?;
                if self.safe {
                    return Err(Refusal::Safe);
                }
                if self.mode == Mode::Rec && self.armed[i] != on {
                    let what = if on { "in" } else { "out" };
                    self.log(format!(
                        "take{id:02}: track {} punched {what} at {}",
                        i + 1,
                        self.fmt_pos(self.pos)
                    ));
                }
                self.armed[i] = on; // during REC this punches the track in or out
                self.arm_memory.clear(); // a selection by hand: what DISARM put away is stale
                self.arms_by_hand = true;
            }
            Command::ArmAll { on } => {
                if self.safe {
                    return Err(Refusal::Safe);
                }
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                // Only a selection made by hand is remembered: after ARM ALL, DISARM leaves
                // nothing to bring back, and the button says ARM ALL again.
                if !on && self.armed.contains(&true) {
                    self.arm_memory = if self.arms_by_hand { on_list(&self.armed) } else { Vec::new() };
                } else if on {
                    self.arm_memory.clear();
                }
                self.arms_by_hand = !on;
                self.armed.fill(on);
            }
            Command::Rearm => {
                if self.safe {
                    return Err(Refusal::Safe);
                }
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                if self.arm_memory.is_empty() {
                    return Err(Refusal::NothingRemembered);
                }
                self.armed.fill(false);
                for i in std::mem::take(&mut self.arm_memory) {
                    self.armed[i] = true;
                }
                self.arms_by_hand = true; // the selection made by hand, back
            }
            // Any time, SAFE or not: it's only what's heard.
            Command::MuteAll { on } => {
                if !on && self.muted.contains(&true) {
                    self.mute_memory = if self.mutes_by_hand { on_list(&self.muted) } else { Vec::new() };
                } else if on {
                    self.mute_memory.clear();
                }
                self.mutes_by_hand = !on;
                self.muted.fill(on);
                self.audio.set_muted(&self.muted);
            }
            Command::Remute => {
                if self.mute_memory.is_empty() {
                    return Err(Refusal::NothingRemembered);
                }
                self.muted.fill(false);
                for i in std::mem::take(&mut self.mute_memory) {
                    self.muted[i] = true;
                }
                self.mutes_by_hand = true;
                self.audio.set_muted(&self.muted);
            }
            Command::AutoInput { on } => self.auto_input = on,
            Command::Transport { mode } => return self.transport(mode),
            Command::Rtz => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                self.jump(0, self.plays());
            }
            Command::ClearClip { track } => {
                let i = self.track(track)?;
                self.clipped[i] = false;
            }
            Command::ClearClips => {
                self.clipped.fill(false);
                self.audio.clear_clips();
            }
            // Any time, SAFE or not: it's only what's heard.
            Command::Mute { track, on } => {
                let i = self.track(track)?;
                self.muted[i] = on;
                self.mute_memory.clear(); // a selection by hand: what UNMUTE put away is stale
                self.mutes_by_hand = true;
                self.audio.set_muted(&self.muted);
            }
            // Any time, REC included: it's only what's heard.
            Command::Phase { track, on } => {
                let i = self.track(track)?;
                self.flipped[i] = on;
                self.audio.set_flipped(&self.flipped);
            }
            // Any time, REC included: it's only what's heard.
            Command::MixSet { mix, track, db, pan } => {
                let k = Some(mix as usize).filter(|&k| k < self.mixes.len()).ok_or(Refusal::NoMix)?;
                let i = self.track(track)?;
                let s = &mut self.mixes[k].strips[i];
                if let Some(db) = db {
                    s.db = db.clamp(MIX_OFF_DB, MIX_MAX_DB);
                }
                if let Some(pan) = pan {
                    s.pan = pan.clamp(-1.0, 1.0);
                }
                let (l, r) = mix_gains(*s);
                self.audio.set_mix_gains(k, i, l, r);
                self.mix_changes += 1;
            }
            // Any time, REC included: it's only what's heard. By the mix's name (the deck's are
            // the engine's mixes; one following another is the interface's).
            Command::MixOut { name, db } => {
                let k = self.mixes.iter().position(|m| m.name == name).ok_or(Refusal::NoMix)?;
                let db = db.clamp(MIX_OFF_DB, MIX_OUT_MAX_DB);
                self.mixes[k].out_db = db;
                self.audio.set_mix_out(k, db);
                self.mix_changes += 1;
            }
            Command::Solo { track, on } => {
                let i = self.track(track)?;
                self.soloed[i] = on;
                self.audio.set_soloed(self.control(), &self.soloed);
                self.mix_changes += 1;
            }
            Command::Mono { on } => {
                self.mono = on;
                self.audio.set_mono(self.control(), on);
                self.mix_changes += 1;
            }
            // Any time: it's only where a surface goes.
            Command::SelectTrack { track } => {
                self.track(track)?;
                self.selected = Some(Selected { track, n: self.selected.map_or(0, |s| s.n) + 1 });
            }
            Command::MarkNote { mark, ref text } => {
                let tk = &self.takes[self.cur];
                let pos = *(mark as usize)
                    .checked_sub(1)
                    .and_then(|i| tk.marks.get(i))
                    .ok_or(Refusal::NotOnMark)?;
                let note = clean_note(text);
                if tk.notes.get(&pos).map_or(note.is_empty(), |n| *n == note) {
                    return Ok(());
                }
                if let Some(st) = &mut self.store {
                    st.note(id, pos, &note).map_err(Refusal::Other)?;
                }
                let notes = &mut self.takes[self.cur].notes;
                if note.is_empty() {
                    notes.remove(&pos);
                } else {
                    notes.insert(pos, note);
                }
            }
            // Scenes are the engine's (dexter-tape's `Scenes`), over the deck's mixes.
            Command::SceneStore { .. } | Command::SceneRecall { .. } | Command::SceneErase { .. } => {
                return Err(Refusal::Other("scenes are kept by the engine".into()));
            }
            // A name is kept with the project, which the engine has: with none, nowhere keeps it.
            Command::TrackName { track, .. } => {
                self.track(track)?;
                return Err(Refusal::NoProject);
            }
            // The interface's own inputs: the engine answers them, on a Focusrite.
            Command::InputSet { .. } | Command::InputMute { .. } => {
                return Err(Refusal::Other("there's no interface mixer here".into()));
            }
            // The interface's own controls: the engine answers them, on a Focusrite.
            Command::InterfaceSet { .. } => return Err(Refusal::Other(rec_protocol::NO_PANEL.into())),
            // The talkback: the engine answers it, on a Focusrite with one.
            Command::Talk { .. } | Command::TalkTo { .. } | Command::TalkLevel { .. } => {
                return Err(Refusal::Other(rec_protocol::NO_TALKBACK.into()));
            }
            Command::Mark => {
                let pos = self.pos;
                // A mark sits on audio: past the end only while recording, which extends it.
                if pos > self.takes[self.cur].length && self.mode != Mode::Rec {
                    return Err(Refusal::PastEnd);
                }
                if mark_near(&self.takes[self.cur].marks, pos, self.rate).is_some() {
                    return Ok(());
                }
                if let Some(st) = &mut self.store {
                    st.mark(id, pos).map_err(Refusal::Other)?;
                }
                let marks = &mut self.takes[self.cur].marks;
                marks.push(pos);
                marks.sort_unstable();
            }
            Command::Unmark => {
                match self.mode {
                    Mode::Stop => {}
                    Mode::Rec => return Err(Refusal::Recording),
                    _ => return Err(Refusal::Rolling),
                }
                let m =
                    mark_near(&self.takes[self.cur].marks, self.pos, self.rate).ok_or(Refusal::NotOnMark)?;
                if let Some(st) = &mut self.store {
                    st.unmark(id, m).map_err(Refusal::Other)?;
                }
                let tk = &mut self.takes[self.cur];
                if let Some(i) = tk.marks.iter().position(|&x| x == m) {
                    tk.marks.remove(i);
                }
                // Its note goes with it, so a mark made there again starts with none.
                if tk.notes.remove(&m).is_some()
                    && let Some(st) = &mut self.store
                {
                    st.note(id, m, "").map_err(Refusal::Other)?;
                }
            }
            Command::Locate { dir } => {
                let (to, to_end) = self.locate(dir)?;
                // A jump to a mark keeps playing; to the end it stops, as FF does there.
                self.jump(to, !to_end && self.plays());
            }
            Command::Nudge { by_ms } => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                let len = self.takes[self.cur].length;
                let by = by_ms.saturating_mul(self.rate as i64) / 1000;
                // Not past the end of the recording (nor further on, if it's already there).
                self.pos = self.pos.saturating_add(by).clamp(0, len.max(self.pos));
                self.jumped = true;
                // Winding, it stops there; at the end it stops, as locate does.
                if (by > 0 && self.pos >= len) || matches!(self.mode, Mode::Ff | Mode::Rew) {
                    self.mode = Mode::Stop;
                }
            }
            Command::Go { to, then, mark } => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                if mark.is_some() != (to == Target::Mark) {
                    return Err(Refusal::Other("a mark number goes with to: mark, and only with it".into()));
                }
                let play = then == Then::Play;
                let (to, to_end) = match to {
                    Target::Prev => self.locate(-1)?,
                    Target::Next => self.locate(1)?,
                    Target::Zero => (0, false),
                    Target::End => (self.takes[self.cur].length, true),
                    Target::Here => {
                        self.mode = if play { Mode::Play } else { Mode::Stop };
                        return Ok(());
                    }
                    Target::Mark => {
                        let tk = &self.takes[self.cur];
                        let n = mark.unwrap_or(0) as usize;
                        (*n.checked_sub(1).and_then(|i| tk.marks.get(i)).ok_or(Refusal::NotOnMark)?, false)
                    }
                };
                self.jump(to, play && !to_end);
            }
            Command::Trim { mark, by_ms, ms, quiet, before } => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                let rate = self.rate as i64;
                let tk = &self.takes[self.cur];
                let i = (mark as usize)
                    .checked_sub(1)
                    .filter(|&i| i < tk.marks.len())
                    .ok_or(Refusal::NotOnMark)?;
                let from = tk.marks[i];
                // Not past a neighbour, nor so near it that "the mark here" could be either.
                let gap = (MARK_NEAR_S * rate as f64) as i64;
                let lo = if i > 0 { tk.marks[i - 1] + gap } else { 0 };
                let hi = tk.marks.get(i + 1).map_or(tk.length, |&n| n - gap);
                let (lo, hi) = (lo.min(from), hi.max(from));
                let base = if quiet { self.quiet_near(from, lo, hi) } else { from };
                let to = (base + by_ms * rate / 1000).clamp(lo, hi);
                if to != from {
                    if let Some(st) = &mut self.store {
                        st.unmark(id, from).map_err(Refusal::Other)?;
                        if let Err(e) = st.mark(id, to) {
                            self.takes[self.cur].marks.remove(i);
                            return Err(Refusal::Other(e));
                        }
                    }
                    self.takes[self.cur].marks[i] = to;
                    // Its note moves with it.
                    if let Some(note) = self.takes[self.cur].notes.remove(&from) {
                        if let Some(st) = &mut self.store {
                            st.note(id, to, &note)
                                .and_then(|_| st.note(id, from, ""))
                                .map_err(Refusal::Other)?;
                        }
                        self.takes[self.cur].notes.insert(to, note);
                    }
                    // Auto punch-in's points, frozen on this mark, move with it.
                    if let Some((in_, out)) = &mut self.frozen {
                        if *in_ == from {
                            *in_ = to;
                        }
                        if *out == Some(from) {
                            *out = Some(to);
                        }
                    }
                }
                (self.pos, self.jumped) = (to, true);
                let len = ms as i64 * rate / 1000;
                if ms > 0 && before {
                    // Up to the mark, stopping on it.
                    self.pos = (to - len).max(0);
                    self.mode = if self.pos < to { Mode::Play } else { Mode::Stop };
                    self.audition = Some((to, to));
                } else if ms > 0 {
                    self.mode = Mode::Play;
                    self.audition = Some((to, to + len));
                } else {
                    self.mode = Mode::Stop;
                }
            }
            Command::PunchPre => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                self.pre = self.pre.next();
                match self.pre {
                    // Set from off, it rehearses first: REH on, safe, until it's turned off
                    // (Warren, 2026-10-26).
                    Pre::S5 => {
                        let tk = &self.takes[self.cur];
                        self.frozen = Some(punch_points(&tk.marks, self.pos, self.rate));
                        self.rehearse = true;
                    }
                    Pre::Off => (self.frozen, self.run) = (None, None),
                    _ => {}
                }
            }
            Command::Punch => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                if self.pre == Pre::Off {
                    return Err(Refusal::NoPre);
                }
                if self.safe {
                    return Err(Refusal::Safe);
                }
                if !self.armed.contains(&true) {
                    return Err(Refusal::NoneArmed);
                }
                let tk = &self.takes[self.cur];
                let (in_, out) = self.frozen.unwrap_or_else(|| punch_points(&tk.marks, self.pos, self.rate));
                if !self.rehearse && self.no_tape(in_) {
                    return Err(Refusal::ReelFull);
                }
                match self.pre.seconds() {
                    Some(s) => {
                        self.pos = (in_ - (s * self.rate as f64) as i64).max(0);
                        self.jumped = true;
                    }
                    None if self.pos >= in_ => return Err(Refusal::PastIn),
                    None => {}
                }
                self.mode = Mode::Play;
                self.run = Some(Run { in_, out, rehearse: self.rehearse, phase: Phase::PreRoll });
            }
            Command::Rehearse { on } => self.rehearse = on,
            Command::Safe { on } => {
                if on && self.mode == Mode::Rec {
                    return Err(Refusal::SafeInRec);
                }
                self.safe = on;
            }
            Command::NewTake => {
                if self.mode != Mode::Stop {
                    return Err(Refusal::Rolling);
                }
                let id = self.next_id;
                let reel = self.takes[self.cur].reel; // on the reel that's loaded
                self.new_take(reel);
                self.log(format!("take{id:02}: new take"));
            }
            Command::NewReel => {
                if self.mode != Mode::Stop {
                    return Err(Refusal::Rolling);
                }
                if self.reel.is_none() {
                    return Err(Refusal::NoReel);
                }
                // The first with nothing on it, after the last with something, so no number is
                // skipped. Where that's the one that's on, it says so (Warren, 2026-12-27: "nothing
                // changes").
                let used = self.takes.iter().filter(|t| !t.is_blank()).map(|t| t.reel);
                let reel = used.chain(self.trashed.iter().map(|t| t.reel)).max().unwrap_or(0) + 1;
                let tk = &mut self.takes[self.cur];
                if tk.is_blank() && tk.reel == reel {
                    return Err(Refusal::ReelBlank);
                }
                if tk.is_blank() {
                    tk.reel = reel; // the take nothing is on moves to it
                    let id = tk.id;
                    if let Some(s) = &mut self.store {
                        s.on_reel(id, reel);
                    }
                    self.pos = 0;
                } else {
                    self.new_take(reel);
                }
                self.log(format!("take{:02}: on reel {reel}, a new one", self.takes[self.cur].id));
            }
            Command::LoadTake { take } => {
                if self.mode != Mode::Stop {
                    return Err(Refusal::Rolling);
                }
                let i = self.takes.iter().position(|t| t.id == take).ok_or(Refusal::NoTake)?;
                if !self.takes[i].refuse.is_empty() {
                    return Err(Refusal::Other(self.takes[i].refuse.clone()));
                }
                (self.cur, self.pos) = (i, 0);
                (self.pre, self.frozen) = (Pre::Off, None); // PRE froze the old take's points
            }
            Command::Revert => {
                match self.mode {
                    Mode::Stop => {}
                    Mode::Rec => return Err(Refusal::Recording),
                    _ => return Err(Refusal::Rolling),
                }
                if self.safe {
                    return Err(Refusal::Safe);
                }
                let st = self.store.as_mut().filter(|_| self.takes[self.cur].revert);
                let st = st.ok_or(Refusal::NothingToRevert)?;
                let r = st.revert(id).map_err(Refusal::Other)?;
                let tk = &mut self.takes[self.cur];
                (tk.length, tk.recorded, tk.revert) = (r.length, r.recorded, false);
                if r.files.is_empty() {
                    return Err(Refusal::NothingToRevert);
                }
                self.log(format!(
                    "take{id:02}: reverted the last recording ({}); the files are kept, out of the take",
                    r.files.join(", ")
                ));
            }
        }
        Ok(())
    }

    /// Loads a new take, on reel.
    fn new_take(&mut self, reel: u32) {
        let id = self.next_id;
        self.takes.push(Take { id, reel, ..Take::default() });
        if let Some(s) = self.store.as_mut().filter(|_| reel > 0) {
            s.on_reel(id, reel);
        }
        self.next_id += 1;
        (self.cur, self.pos) = (self.takes.len() - 1, 0);
        (self.pre, self.frozen) = (Pre::Off, None); // PRE froze the old take's points
    }

    fn track(&self, track: u32) -> Result<usize, Refusal> {
        Some(track as usize).filter(|&i| i < self.armed.len()).ok_or(Refusal::NoTrack)
    }

    /// Whether the deck plays, or will where a locate is winding to: what a jump keeps.
    fn plays(&self) -> bool {
        self.going.map_or(self.mode == Mode::Play, |g| g.play)
    }

    /// Goes to a mark, zero or the end, to play or stop there: at once, or winding
    /// (`docs/locate.md`). Another jump on the way redirects it, from where it is.
    fn jump(&mut self, to: i64, play: bool) {
        let rate = self.rate as f64;
        let total = self.locate.map_or(0, |l| {
            let d = (to - self.pos).abs() as f64 / rate;
            (l.seconds(d) * rate) as i64
        });
        if total > 0 {
            self.going = Some(Going { from: self.pos, to, play, gone: 0, total });
            self.mode = if to > self.pos { Mode::Ff } else { Mode::Rew };
        } else {
            (self.pos, self.jumped, self.going) = (to, true, None);
            self.mode = if play { Mode::Play } else { Mode::Stop };
        }
    }

    /// Where the previous mark is (dir < 0; zero if none) or the next (the end of the recording
    /// if none), refused during REC; and whether that's the end. While a locate winds they're
    /// from where it's going, so pressed twice it goes two marks.
    fn locate(&self, dir: i32) -> Result<(i64, bool), Refusal> {
        if self.mode == Mode::Rec {
            return Err(Refusal::Recording);
        }
        let tk = &self.takes[self.cur];
        let from = self.going.map_or(self.pos, |g| g.to);
        let t = mark_targets(&tk.marks, from, self.rate);
        if dir < 0 {
            Ok((if t.prev > 0 { tk.marks[t.prev - 1] } else { 0 }, false))
        } else if t.next > 0 {
            Ok((tk.marks[t.next - 1], false))
        } else if from < tk.length {
            Ok((tk.length, true)) // no mark ahead: the end of the recording
        } else {
            Err(Refusal::NoMark)
        }
    }

    fn transport(&mut self, m: Mode) -> Result<(), Refusal> {
        let was = self.mode;
        let result = self.change_mode(m);
        let id = self.takes[self.cur].id;
        let at = self.fmt_pos(self.pos);
        if self.mode == Mode::Rec && was != Mode::Rec {
            self.log(format!("take{id:02}: recording tracks {} from {at}", self.armed_list()));
        } else if was == Mode::Rec && self.mode == Mode::Play {
            self.log(format!("take{id:02}: punched out at {at}"));
        } else if was == Mode::Rec && self.mode != Mode::Rec {
            // Only when it did stop, not for a refused FF or REW during REC.
            self.log(format!("take{id:02}: stopped recording at {at}"));
        }
        result
    }

    fn change_mode(&mut self, m: Mode) -> Result<(), Refusal> {
        match m {
            Mode::Stop => self.mode = Mode::Stop,
            // PLAY toggles with STOP; from REC it punches out and keeps rolling.
            // While a locate winds, it plays on arrival.
            Mode::Play if self.going.is_some() => {
                if let Some(g) = &mut self.going {
                    g.play = true;
                }
            }
            Mode::Play if self.mode != Mode::Play && self.no_tape(self.pos) => {
                return Err(Refusal::TapeEnd);
            }
            Mode::Play => self.mode = if self.mode == Mode::Play { Mode::Stop } else { Mode::Play },
            Mode::Rec => {
                if self.mode == Mode::Rec {
                    self.mode = Mode::Play; // punch out
                } else if self.going.is_some() {
                    return Err(Refusal::Locating);
                } else if self.safe {
                    return Err(Refusal::Safe);
                } else if self.audio.disk_free() <= 0 {
                    return Err(Refusal::DiskFull);
                } else if self.pos >= self.max_pos() {
                    return Err(Refusal::TakeFull);
                } else if self.no_tape(self.pos) {
                    return Err(Refusal::ReelFull);
                } else {
                    self.mode = Mode::Rec; // from STOP starts rolling; from PLAY punches in
                    self.recording = false; // a recording of its own, though no block came between
                }
            }
            Mode::Ff | Mode::Rew => {
                if self.mode == Mode::Rec {
                    return Err(Refusal::Recording);
                }
                if self.mode == m {
                    self.mode = Mode::Stop;
                    return Ok(());
                }
                if m == Mode::Ff {
                    match self.tape_end() {
                        Some(end) if self.pos >= end => return Err(Refusal::TapeEnd),
                        None if self.pos >= self.takes[self.cur].length => return Err(Refusal::EmptyTake),
                        _ => {}
                    }
                }
                (self.mode, self.wound, self.wind_rem, self.going) = (m, 0, 0.0, None);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
