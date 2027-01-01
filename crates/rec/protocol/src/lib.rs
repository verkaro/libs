//! The engine protocol, version 5: what the engine and its clients (the deck server, terminal
//! decks, scripts) say to each other over a unix socket. `docs/engine-protocol.md` describes it
//! in full.
//!
//! Newline-delimited JSON. On connect the engine sends a [`Hello`]. Then the client sends
//! [`Request`]s, each answered in turn by a [`Message`] that has the request's `id` as `re`. A
//! client that subscribes is also sent state, log lines and the take list without asking:
//! messages with no `re`.
//!
//! Moved in from Dexter's `crates/protocol` on 2026-12-31 (`VENDORED.md`), so vkro's recorder speaks
//! it too. The documents named as `docs/…` here are Dexter's.
//!
//! Two traits: [`Engine`] is the engine as its socket server sees it, with clients that each
//! have their own peaks; [`Console`] is the engine as one client sees it, which the deck server
//! and the terminal deck run on.

use std::collections::BTreeMap;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use serde_json::Value;

mod inputs;
pub use inputs::{PortSaid, TrackInput, ad, short_mix, track_input};

/// The protocol version. A client refuses an engine that speaks another.
pub const VERSION: u32 = 5;

/// The most clients an engine serves at once.
pub const MAX_CLIENTS: usize = 16;

/// The engine's first line on every connection.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Hello {
    pub protocol: u32,
    /// Frames a second.
    pub rate: u32,
    /// The sample format: `24-bit`, always (`docs/reel.md`).
    pub format: String,
    /// The project's name, or empty for takes in memory.
    pub project: String,
    /// The project's directory, absolute, or empty for takes in memory.
    pub dir: String,
    /// The simulation, not JACK.
    pub sim: bool,
    /// The tracks' names (some may be empty).
    pub tracks: Vec<String>,
    /// The tracks' numbers, from 1: a hidden track leaves a gap (`docs/utility.md`, "Tracks").
    /// None said: 1 to n.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub numbers: Vec<u32>,
    /// Overdubs are placed by JACK's figures alone (no loopback measured at this start of
    /// JACK), whose extra latency this is: `46`, or `23/24` for `-I`/`-O` that differ. Empty
    /// when they're placed with the loopback, and under the simulation (`docs/kiosk.md`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lat: String,
    /// The loopback cable at this start of JACK (`docs/loopback.md`): `measured` through it,
    /// `none` (the machine has no cable: the grey LAT), `failed` (nothing came back), or
    /// `unasked` (no answer yet, so no bursts were played). Empty under the simulation.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cable: String,
    /// The ports it's measured through, or would be: empty when JACK has none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cable_out: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cable_in: String,
    /// The rig's loop it's measured through, by the interface's names (`S/PDIF 1 → S/PDIF 1`;
    /// `docs/loopback.md`); empty when it's the machine's cable, or none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cable_loop: String,
    /// JACK's period, frames (the project's mode's: `docs/monitor.md`); 0 under the simulation
    /// with takes in memory, and from an engine older than it.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub period: u32,
    /// The engine's build (`dexter-build`: `0.1.0 · c63a500`), for the UTILITY screen. Empty
    /// from an engine older than it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub build: String,
    /// The project's mode (`docs/monitor.md`): `tracking` or `overdub`, as its `dexter.yaml` says.
    /// Empty for takes in memory, and from an engine older than it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    /// What the engine warned of at its start, before it served, in the log's order: that a
    /// track records nothing, say. For a client to tell a screen that comes later, which never
    /// saw them in the log. None at a start with none, and from an engine older than it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl Hello {
    /// For status bars, e.g. "48 kHz · 24-bit".
    pub fn rate_text(&self) -> String {
        format!("{} kHz · {}", self.rate as f64 / 1000.0, self.format)
    }

    /// Track i's number, as screens label it.
    pub fn number(&self, i: usize) -> u32 {
        self.numbers.get(i).copied().unwrap_or(i as u32 + 1)
    }

    /// The position of the track numbered n, if the engine has it.
    pub fn track_numbered(&self, n: u32) -> Option<usize> {
        if self.numbers.is_empty() {
            return (n >= 1 && (n as usize) <= self.tracks.len()).then(|| n as usize - 1);
        }
        self.numbers.iter().position(|&m| m == n)
    }

    /// A position in frames as nanoseconds, rounded down (0 when the rate isn't known).
    pub fn frames_to_ns(&self, frames: i64) -> i64 {
        if self.rate == 0 { 0 } else { (frames as i128 * 1_000_000_000 / self.rate as i128) as i64 }
    }
}

/// Who a client is, for the others to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The deck server, with the page.
    Deck,
    /// A terminal deck (`dexter --tty` on a terminal).
    Tty,
    /// A script (`dexter --tty` reading commands, or anything else).
    Script,
    /// dexter-mixer, which follows the project open and sends no commands (`docs/mixer.md`).
    Mixer,
    /// dexter-surface, a control surface (the FaderPort): the transport, arming and muting by
    /// hand, and the track it's on (`surface_track`).
    Surface,
}

impl Role {
    /// As people call it, e.g. in "deck server connected".
    pub fn name(self) -> &'static str {
        match self {
            Role::Deck => "deck server",
            Role::Tty => "terminal deck",
            Role::Script => "script",
            Role::Mixer => "mixer",
            Role::Surface => "control surface",
        }
    }
}

/// The transport mode.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Stop,
    Play,
    Rec,
    Ff,
    Rew,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Stop, Mode::Play, Mode::Rec, Mode::Ff, Mode::Rew];

    /// Its name on the socket, e.g. `rec`.
    pub fn name(self) -> &'static str {
        match self {
            Mode::Stop => "stop",
            Mode::Play => "play",
            Mode::Rec => "rec",
            Mode::Ff => "ff",
            Mode::Rew => "rew",
        }
    }

    pub fn from_name(s: &str) -> Option<Mode> {
        Mode::ALL.into_iter().find(|m| m.name() == s)
    }
}

/// The time each track's meter runs on. On REW and FF one showing the tape runs on the tape's
/// time, not the clock's: at 8x it falls 8 times as fast, so a gap in the music shows as one.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeterClock {
    /// While winding at the last state: the take, and where.
    wound: Option<(u32, i64)>,
}

impl MeterClock {
    /// The seconds to move each track's meter by at state s, dt seconds after the last one.
    pub fn step(&mut self, s: &State, rate: u32, dt: f64) -> Vec<f64> {
        let now = matches!(s.mode, Mode::Ff | Mode::Rew).then_some((s.take, s.position));
        let tape = match (std::mem::replace(&mut self.wound, now), now) {
            (Some((was, from)), Some((take, to))) if was == take && rate > 0 => {
                dt.max((to - from).unsigned_abs() as f64 / rate as f64)
            }
            _ => dt,
        };
        // An armed track is on its input, unless AUTO INPUT has it show the tape.
        s.tracks.iter().map(|t| if t.armed && !s.auto_input { dt } else { tape }).collect()
    }
}

/// The deck's state, as one client sees it. Positions are frames.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub mode: Mode,
    pub position: i64,
    /// Winding to a mark, zero or the end by itself (`docs/locate.md`): `mode` is `ff` or `rew`
    /// meanwhile. Absent otherwise, and in a project whose jumps are at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub winding_to: Option<WindingTo>,
    /// The reel the loaded take is on (`docs/reel.md`); absent where there's none (takes in
    /// memory).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reel: Option<ReelState>,
    pub safe: bool,
    /// The loaded take's number.
    pub take: u32,
    pub take_count: u32,
    /// The loaded take's length.
    pub take_length: i64,
    /// The loaded take's marks, sorted; mark n is `marks[n-1]`.
    pub marks: Vec<i64>,
    /// Their notes (`docs/screen.md`), `notes[n-1]` mark n's, empty for none; left out when no
    /// mark has one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// Each mix's peak in dBFS since this client's last state, as `tracks`' are: what goes out
    /// of Dexter's mix, after its output level (`docs/screen.md`, the outputs' meters). In the
    /// mixes' order; left out by an engine from before them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mix_peaks: Vec<f32>,
    /// Recording time left at the configured track count.
    pub disk_left_s: i64,
    pub tracks: Vec<Track>,
    pub health: Health,
    /// Who's connected, by role.
    pub clients: Vec<Role>,
    /// Auto punch-in; none said (a state from before it) is off.
    #[serde(default)]
    pub punch: Punch,
    /// Moves whenever the patch bay's graph or undo changes: a screen showing the patch bay
    /// asks for its matrix again.
    #[serde(default)]
    pub patch: u64,
    /// An export the engine is writing (`docs/export.md`), if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub export: Option<ExportState>,
    /// An import the engine is writing (`docs/utility.md`, "Import"), if there is one: the take
    /// it goes into, and files done of all there are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import: Option<ExportState>,
    /// The tracks ArmAll off and MuteAll off remembered, for Rearm and Remute (0: none).
    #[serde(default)]
    pub arm_memory: u32,
    #[serde(default)]
    pub mute_memory: u32,
    /// Auto input ([`Command::AutoInput`]).
    #[serde(default)]
    pub auto_input: bool,
    /// [`Command::Revert`] would take back the loaded take's last recording. Absent (from an
    /// engine before it) is false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub revert: bool,
    /// The track a control surface is on ([`Control::SurfaceTrack`]), for the page to mark;
    /// absent with none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_track: Option<u32>,
    /// The mix (from 0) the control surface's fader plays, and the interface input it's on
    /// (`S/PDIF 1`, MIX's INPUTS), when it says so; absent with none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_mix: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_input: Option<String>,
    /// A control surface's client says its surface is open (plugged in, its port held).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub surface_open: bool,
    /// The track a page's strip cursor last went to ([`Command::SelectTrack`]), for a control
    /// surface to follow; absent until one has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected: Option<Selected>,
    /// Moves whenever a level, a pan or a SOLO changes in the mixes: a client showing them asks
    /// for them again (`mixes`).
    #[serde(default)]
    pub mixes: u64,
    /// On a Focusrite, whether its clock is locked (`docs/interface.md`); absent on any other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<bool>,
    /// Moves whenever the interface's own controls change (`interface`): a client showing them
    /// asks for them again.
    #[serde(default)]
    pub interface: u64,
    /// Moves whenever a track is renamed: a client showing the names asks for them again
    /// (`tracks`).
    #[serde(default)]
    pub names: u64,
    /// MONO ([`Command::Mono`]): the control room's mix, and those following it, summed to
    /// mono. Absent (from an engine before it) is off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mono: bool,
    /// The scenes (`docs/screen.md`, "Scenes"): which are stored, which was last stored or
    /// recalled, and whether the mixes have moved since. Absent: none stored, none recalled.
    #[serde(default, skip_serializing_if = "Scenes::is_empty")]
    pub scenes: Scenes,
    /// TALK ([`Command::Talk`]): the interface's talkback on, from Dexter or its own button.
    /// Absent (from an engine before it) is off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub talk: bool,
}

impl State {
    /// The tape from the counter to where it ends for the loaded take, frames: past the take's end
    /// is what's left of the reel, and there a recording stops. None: no reels.
    pub fn tape_left(&self) -> Option<i64> {
        self.reel.map(|r| (self.take_length + r.left.max(0) - self.position).max(0))
    }
}

/// The loaded reel ([`State::reel`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReelState {
    /// From 1.
    pub number: u32,
    /// How long it is, frames: the same on every track.
    pub length: i64,
    /// The tape left after its takes, frames; below 0 only for a take from before reels
    /// that's longer than one: a recording stops at the end.
    pub left: i64,
}

/// The dots for scenes: 1 to this.
pub const SCENES: u32 = 5;

/// What the dots show ([`State::scenes`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scenes {
    /// The numbers stored (from 1), in order.
    #[serde(default)]
    pub stored: Vec<u32>,
    /// The one last stored or recalled, while it's stored; 0 for none.
    #[serde(default)]
    pub recalled: u32,
    /// The mixes have moved since: recalling it again would change something.
    #[serde(default)]
    pub moved: bool,
}

impl Scenes {
    pub fn is_empty(&self) -> bool {
        self.stored.is_empty() && self.recalled == 0
    }
}

/// Where a locate is winding to, and what it does there ([`State::winding_to`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindingTo {
    /// Frames.
    pub position: i64,
    /// It plays on arrival; else it stops there.
    pub play: bool,
}

/// A track selected on a page ([`Command::SelectTrack`]): the track, and the count of selections
/// so far, which moves with every one (the same track again too), so a surface follows each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Selected {
    pub track: u32,
    pub n: u64,
}

/// An export under way: the take, the files done of all there are, and whether it's waiting
/// for the transport to stop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportState {
    pub take: u32,
    pub done: u32,
    pub total: u32,
    pub waiting: bool,
}

/// PRE: the pre-roll before an auto punch-in. Off means no auto punch-in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pre {
    #[default]
    Off,
    #[serde(rename = "5s")]
    S5,
    #[serde(rename = "15s")]
    S15,
    /// From wherever the performer parked, before the in-point.
    Roll,
}

impl Pre {
    /// The next setting as PRE steps: off, 5 s, 15 s, ROLL, off.
    pub fn next(self) -> Pre {
        match self {
            Pre::Off => Pre::S5,
            Pre::S5 => Pre::S15,
            Pre::S15 => Pre::Roll,
            Pre::Roll => Pre::Off,
        }
    }

    /// The pre-roll in seconds, for 5 s and 15 s.
    pub fn seconds(self) -> Option<f64> {
        match self {
            Pre::S5 => Some(5.0),
            Pre::S15 => Some(15.0),
            _ => None,
        }
    }
}

/// Where an auto punch-in pass is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pass {
    /// No pass.
    #[default]
    None,
    /// Rolling toward the in-point.
    PreRoll,
    /// Between the in- and out-points: recording, or rehearsing.
    In,
}

/// Auto punch-in, as the deck has it (`docs/autopunch.md`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Punch {
    pub pre: Pre,
    /// The in-point: frozen when PRE was set, else where it would be from the counter.
    #[serde(rename = "in")]
    pub in_point: i64,
    /// The out-point; none: the end of the recording, and it records until STOP.
    #[serde(rename = "out")]
    pub out_point: Option<i64>,
    /// Whether PRE has frozen the points.
    pub frozen: bool,
    /// Whether PUNCH would start a pass now.
    pub ready: bool,
    /// Passes run with nothing recorded.
    pub rehearse: bool,
    pub pass: Pass,
}

/// What the deck plays a track from ([`Track::source`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayedFrom {
    /// It's on its input, recording it or not.
    Input,
    Tape,
    /// Neither: not armed, and the deck stopped or winding.
    Silent,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub armed: bool,
    /// Armed while the deck is in REC: punched in.
    pub recording: bool,
    /// The peak since this client's previous state, dBFS.
    pub peak_db: f32,
    /// Latched until ClearClip or ClearClips.
    pub clipped: bool,
    /// Muted: out of what PLAY sends (the monitor mix, or its own out); never what's recorded.
    #[serde(default)]
    pub muted: bool,
    /// The loaded take has audio on this track: recording on it replaces some of that. Absent
    /// (from an engine before it) is false.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recorded: bool,
    /// SOLO: the control room's mix hears the soloed tracks alone (`docs/monitor.md`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub soloed: bool,
    /// Polarity flipped (Ø): played inverted, in the mixes and on its own out, and exported so;
    /// never what's recorded.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
    /// What the deck plays it from, by the deck's own choice. A mute doesn't change it: a muted
    /// track is heard from neither, and this is what it would be heard from. None (absent): an
    /// engine from before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<PlayedFrom>,
}

/// A track's level at and below this, dB, is off in a mix.
pub const MIX_OFF_DB: f64 = -80.0;
/// The most a track's level in a mix goes to, dB.
pub const MIX_MAX_DB: f64 = 6.0;
/// The most a mix's output level goes to, dB: as the mix plays without one
/// (`docs/monitor-page.md`). Off is [`MIX_OFF_DB`] and below, as a track's.
pub const MIX_OUT_MAX_DB: f64 = 0.0;

/// Where a control surface is ([`Control::SurfaceTrack`]): its track, the mix its fader plays,
/// and an interface input in place of a track.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SurfaceFocus {
    pub track: Option<u32>,
    pub mix: Option<u32>,
    pub input: Option<String>,
    /// The surface itself is open (plugged in, its port Dexter's), not only its program running.
    pub open: bool,
}

/// What the engine says when there's no Focusrite panel to work.
pub const NO_PANEL: &str = "there's no interface panel here";
/// The refusal of TALK off a Focusrite with a talkback.
pub const NO_TALKBACK: &str = "there's no talkback here: it's a Focusrite's own";

/// A Focusrite's own controls as the engine works them (`docs/interface.md`, [`Control::Interface`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelInfo {
    /// Each input's switches, as it has them.
    pub inputs: Vec<PanelInput>,
    /// 48V by the inputs each switch powers.
    pub phantom: Vec<PanelPhantom>,
    /// 48V kept through a power cycle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persists: Option<bool>,
    /// The clock now (`Internal`), and those there are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clock: Option<String>,
    #[serde(default)]
    pub clocks: Vec<String>,
    /// The clock locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dim: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mute: Option<bool>,
    /// What each capture channel records now (from 1), by source name.
    pub captures: Vec<String>,
    /// The router's sources, by name.
    pub sources: Vec<String>,
    /// The outputs it feeds, by the names a rig gives them (`LINE 6`, `S/PDIF 1`).
    #[serde(default)]
    pub outputs: Vec<String>,
    /// The rig that keeps these, if one is the project's interface's.
    #[serde(default)]
    pub rig: Option<String>,
    /// What the rig sets at the next start: its clock, and the capture channels it names (by
    /// number, as text: JSON's keys are).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig_clock: Option<String>,
    #[serde(default)]
    pub rig_captures: BTreeMap<String, String>,
    /// The rig's prints at the next start (`docs/monitor.md`, "Prints"): each output cabled to
    /// an input.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub rig_prints: BTreeMap<String, String>,
    /// The prints at this start, each with what it records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prints: Vec<PanelPrint>,
    /// The outputs a print can be from: those a mix of the project's reaches, and those the rig
    /// has a print from.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub print_outputs: Vec<String>,
}

/// A print at this start: its output, its input, and what it records (`AUX 1 L`, `PCM 13`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelPrint {
    pub out: String,
    pub input: String,
    pub of: String,
}

/// An input's switches; each absent where the input hasn't it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelInput {
    /// From 1.
    pub n: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inst: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pad: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air: Option<bool>,
}

/// A 48V switch: the inputs it powers (`1-4`), and whether it's on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelPhantom {
    pub inputs: String,
    pub on: bool,
}

/// A monitor mix as the engine runs it (`docs/monitor.md`): a tape return of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MixInfo {
    pub name: String,
    /// The control room's: SOLO is heard in it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub control: bool,
    /// The engine's two ports for it, left and right (`dexter:monitor_L`, `dexter:mix2_L`…).
    pub ports: Vec<String>,
    /// Each track's level and pan in it.
    pub tracks: Vec<MixStrip>,
    /// On a Focusrite (`docs/monitor.md`): where it goes on the interface, a line for it and
    /// one for each mix following it (`MAIN: LINE 7, LINE 8`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hw: Vec<String>,
    /// On a Focusrite: what the interface couldn't do, said plainly ("track 17's input (ADAT 8)
    /// isn't in the mixer: it isn't heard live").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    /// On a Focusrite: the interface's inputs in its mixer that aren't a track's, each with its
    /// level and pan in this mix ([`Command::InputSet`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub inputs: Vec<InputStrip>,
    /// Its outputs' levels ([`Command::MixOut`], `docs/monitor-page.md`): its own, then each
    /// mix following it (MAIN, on a Focusrite).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outs: Vec<OutStrip>,
    /// Dexter's mix beside the interface's: the tape alone, never a live input
    /// (`docs/monitor.md`, "The interface's mixes and Dexter's").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tape_only: bool,
    /// On a Focusrite: the tracks (by place) recording a print's input, which this mix reaches
    /// the output of (`docs/monitor.md`, "Prints"). On their inputs they're never heard in it,
    /// so their levels here do nothing; their tape plays at them as any track's does.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub held: Vec<u32>,
    /// On an interface with a talkback: whether it's heard in this mix while TALK is on
    /// ([`Command::TalkTo`]). Absent: it can't be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talkback: Option<bool>,
    /// TALK's level ([`Command::TalkLevel`]), on a mix that can hear the talkback.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talk_db: Option<f64>,
}

/// A mix's output, by the mix's name (one following another has its own), and its level.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OutStrip {
    pub name: String,
    /// dB, [`MIX_OFF_DB`] (off) to [`MIX_OUT_MAX_DB`].
    pub db: f64,
    /// Under the interface's monitor knob: `db` is the knob's, and it isn't Dexter's to set.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub knob: bool,
}

/// An input of the interface's that isn't a track's (`S/PDIF 1`, a click), in a mix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InputStrip {
    /// Its source, as the interface names it: `S/PDIF 1`.
    pub input: String,
    pub db: f64,
    pub pan: f64,
    /// Muted: off in every mix.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// A print's input, in a mix reaching a print's output: never heard in it, whatever its
    /// level (`docs/monitor.md`, "Prints").
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub held: bool,
}

/// A track's level (dB, [`MIX_OFF_DB`] to [`MIX_MAX_DB`]; 0 is the level the mix's headroom
/// gives) and pan (−1 left to 1 right, constant power) in a mix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MixStrip {
    pub db: f64,
    pub pan: f64,
}

/// The engine's own ports for mix k (from 0), without the client's name: the first is the
/// monitor, `monitor_L` and `monitor_R`, as before there were mixes; then `mix2_L`, `mix2_R`…
pub fn mix_ports(k: usize) -> [String; 2] {
    if k == 0 {
        ["monitor_L".into(), "monitor_R".into()]
    } else {
        [format!("mix{}_L", k + 1), format!("mix{}_R", k + 1)]
    }
}

/// Whether a recording is sound, most important first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Health {
    /// Set by a client when it can't reach the engine; never sent.
    #[serde(skip)]
    pub engine_down: bool,
    /// The latest write error, if any: a recording may be incomplete.
    pub write_error: String,
    /// Frames the disk couldn't take in time, replaced by silence.
    pub dropped: i64,
    /// The audio server's count since the engine started.
    pub xruns: i64,
    /// The audio server's load, percent.
    pub dsp_load: f32,
    /// How full the buffer between audio and disk is, 0–1.
    pub buffer_fill: f32,
    /// Periods in which playback had nothing to play.
    pub underruns: i64,
    /// The monitor mix went past full scale (MIX CLIP): latched until ClearClips.
    #[serde(default)]
    pub mix_clip: bool,
}

/// One take, for the take lists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TakeInfo {
    pub id: u32,
    /// Frames.
    pub length: i64,
    pub marks: u32,
    /// The reel it's on (`docs/reel.md`), from 1; absent where there's none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reel: Option<u32>,
    /// Some of it was placed by JACK's figures alone, whose extra latency (`-I`/`-O`) this was:
    /// `46`, or `23/24` when they differ. Empty when not (`docs/kiosk.md`, the red `LAT`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub lat: String,
}

/// One line of the engine's log.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LogLine {
    /// Local time, `15:04:05`.
    pub time: String,
    /// For the people at the deck: the page shows these.
    pub warn: bool,
    pub text: String,
}

/// The rig as the engine found it at its start: what places every overdub (`docs/loopback.md`).
/// For the UTILITY screen's LATENCY tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rig {
    /// `jack`, or `sim` for the simulation, which has no latency.
    pub backend: String,
    /// Frames a second, and frames a period (0 under the simulation).
    pub rate: u32,
    pub period: u32,
    /// The port whose playback latency counts (the monitor's first, else the first direct
    /// out), and that latency; empty and 0 when there's none.
    pub heard_at: String,
    pub playback_latency: i64,
    pub loopback: RigLoopback,
    pub tracks: Vec<RigTrack>,
}

/// The loopback: what `engine.yaml` asks for, and what the engine found at this start of JACK.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RigLoopback {
    /// `off`, `first` (the first physical output and input, the default) or `ports`.
    pub setting: String,
    /// The ports measured through; empty when none were.
    pub out: String,
    #[serde(rename = "in")]
    pub input: String,
    /// Frames added to every track's round trip.
    pub extra: i64,
    /// What happened, as the log said it.
    pub note: String,
    /// The extra was measured through the loopback (now, or earlier at this start of JACK).
    #[serde(default)]
    pub measured: bool,
    /// The project's rig's loop, by the interface's names (`S/PDIF 1 → S/PDIF 1`;
    /// `docs/loopback.md`), when it's that, not the machine's cable, measured through.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub via: String,
    /// Of the extra, what the rig adds for the converters a digital loop skips.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub converters: i64,
}

fn is_zero_i64(n: &i64) -> bool {
    *n == 0
}

/// One track's placement: an overdub is placed back by `round_trip`, which is the playback
/// latency, the capture latency, the track's `offset:` and the loopback's extra. The capture
/// latency is JACK's for the track's own input port, from whatever is connected to it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RigTrack {
    pub name: String,
    /// As `dexter.yaml` names it; empty when unpatched.
    pub input: String,
    /// What's connected to the track's own input port now, which is what it records (and what
    /// places it): the input, or whatever the patch bay routes there.
    #[serde(default)]
    pub connected: Vec<String>,
    pub capture_latency: i64,
    pub offset: i64,
    /// What the rig's `offsets` add for the source connected to it (the OctoPre's over ADAT),
    /// in the round trip.
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub source_offset: i64,
    pub round_trip: i64,
}

/// The project's settings the page's PROJECT tab shows (`docs/utility.md`), as `dexter.yaml`
/// has them now.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectInfo {
    pub crossfade_ms: f64,
    pub buffer: f64,
    /// MIX LEVEL: the monitor mix's level, dB around its headroom (`docs/utility.md`, "Tracks").
    #[serde(default)]
    pub mix_db: f64,
    /// Where PLAY's mix goes: left, right.
    pub monitor: Vec<String>,
    /// JACK's settings, shown only: the rig's business.
    pub jack: ProjectJack,
    /// The outputs the monitor can go to: the interface's.
    pub outputs: Vec<String>,
    /// Settings saved that take effect at the next engine start (`buffer`, `monitor`, `mixes`).
    pub pending: Vec<String>,
    /// The monitor mixes as `dexter.yaml` has them (none listed: one, CONTROL ROOM, on
    /// `monitor`).
    #[serde(default)]
    pub mixes: Vec<MixDef>,
    /// The Focusrite the project runs on, when it is on one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<InterfaceInfo>,
}

/// A monitor mix as `dexter.yaml` has it (`docs/monitor.md`), for the PROJECT tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct MixDef {
    pub name: String,
    /// The two ports its tape return goes to, left and right; empty: nowhere until patched.
    #[serde(default)]
    pub out: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub control: bool,
    /// In a change: its name before, so its levels go with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// On a Focusrite: the interface's outputs it reaches, in pairs (`LINE 9`, `LINE 10`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hw: Vec<String>,
    /// The mix whose levels and tape return it shares, on a Focusrite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<String>,
    /// On a Focusrite: the talkback is heard in it while TALK is held.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub talkback: bool,
}

/// A Focusrite the project runs on (`docs/monitor.md`), for the PROJECT tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct InterfaceInfo {
    /// `Scarlett 18i20 USB`.
    pub name: String,
    /// The outputs a mix's `hw` can name: `LINE 1`… `ADAT 1`… `S/PDIF 1`…
    pub outputs: Vec<String>,
    /// It has speaker switching (ALT), and what the project sets it to (none: as found).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub speaker_switching: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker_switching_set: Option<bool>,
}

/// What the PROJECT tab sets on a Focusrite: each given is written into `focusrite:`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FocusriteSet {
    /// On, off, or null: as found.
    #[serde(default)]
    pub speaker_switching: Option<bool>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ProjectJack {
    pub driver: String,
    pub device: String,
    pub rate: i64,
    pub period: i64,
    pub periods: i64,
    pub input_latency: i64,
    pub output_latency: i64,
}

/// The PROJECT tab's changes: each one given is written to `dexter.yaml`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crossfade_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buffer: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub monitor: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix_db: Option<f64>,
    /// The monitor mixes, all of them, from the next engine start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixes: Option<Vec<MixDef>>,
    /// On a Focusrite, from the next engine start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focusrite: Option<FocusriteSet>,
}

/// The TRACKS tab's list (`docs/utility.md`, "Tracks"): every track in `dexter.yaml`, hidden
/// ones too, and what they can be connected to.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackList {
    pub tracks: Vec<TrackEntry>,
    /// The interface's inputs and outputs, as a track's input and out can be.
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    /// The list saved differs from the one the engine started with (offsets aside, which take
    /// effect at once): RESTART ENGINE applies it.
    pub pending: bool,
    /// The most tracks a project has.
    pub max: u32,
}

/// One track of the list, as `dexter.yaml` has it, and whether any take has audio on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TrackEntry {
    /// From 1; fixed.
    pub number: u32,
    #[serde(flatten)]
    pub edit: TrackEdit,
    pub recorded: bool,
    /// The port its input is, where `input` names it another way (`1`, from `--list`); empty
    /// when unpatched, or when it isn't one of the interface's.
    #[serde(default)]
    pub port: String,
    /// What the patch bay has the track record now, when it isn't what's saved
    /// (`docs/repatch.md`: for the session only): a port, or empty for nothing. Left out when
    /// it's as saved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patched: Option<String>,
}

/// What a track list saves as a track's input: the port it names, or empty for none
/// ([`TrackEntry::port`], and the input as written when that's not one of the interface's).
pub fn saved_input(port: &str, input: &str) -> String {
    match input {
        _ if !port.is_empty() => port.to_string(),
        "none" => String::new(),
        _ => input.to_string(),
    }
}

/// Each track's input as patched now (by number, as [`TrackEntry::patched`] says it), against
/// what the list saves.
pub fn mark_patched(list: &mut TrackList, now: &[(usize, String)]) {
    for e in &mut list.tracks {
        let Some((_, p)) = now.iter().find(|(n, _)| *n == e.number as usize) else { continue };
        if *p != saved_input(&e.port, &e.edit.input) {
            e.patched = Some(p.clone());
        }
    }
}

/// A track as the TRACKS tab saves it. `input` is a port, a number from `--list`, or `none`
/// (unpatched); `out` a port, or empty for the mix.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrackEdit {
    pub name: String,
    pub input: String,
    #[serde(default)]
    pub out: String,
    /// In the monitor mix; none said: as it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<bool>,
    #[serde(default)]
    pub offset: i64,
    #[serde(default)]
    pub hidden: bool,
}

/// An import, as [`Control::Import`] asks for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ImportRequest {
    pub files: Vec<String>,
    #[serde(default)]
    pub names: Vec<String>,
    /// The first track's number.
    pub track: u32,
    #[serde(default)]
    pub new_take: bool,
}

/// How REW and FF gather speed (the user's `settings.yaml`, `wind:`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WindSettings {
    pub start_speed: f64,
    pub start_seconds: f64,
    pub ramp_seconds: f64,
    pub top_speed: f64,
    /// The whir as the tape winds (`docs/screen.md`, "The sound of a wind"): how loud at 8x and over, dBFS,
    /// [`WIND_SOUND`]; [`MIX_OFF_DB`] and below, as when it's left out, is off.
    #[serde(default = "sound_off")]
    pub sound: f64,
}

/// How loud the whir can be, dBFS.
pub const WIND_SOUND: std::ops::RangeInclusive<f64> = -60.0..=-20.0;

fn sound_off() -> f64 {
    MIX_OFF_DB
}

/// The engine, for `dexter`: which project, and whether it records.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub pid: u32,
    pub dir: String,
    pub project: String,
    pub mode: Mode,
    pub sim: bool,
    pub clients: Vec<Role>,
}

/// Seconds: a mark this near another isn't made, and a mark this near the counter is the one
/// UNMARK removes.
pub const MARK_NEAR_S: f64 = 0.1;

/// The mark nearest pos, if one is within [`MARK_NEAR_S`]: the one UNMARK removes.
pub fn mark_near(marks: &[i64], pos: i64, rate: u32) -> Option<i64> {
    let near = |m: i64| (m - pos).abs();
    marks.iter().copied().filter(|&m| (near(m) as f64) < MARK_NEAR_S * rate as f64).min_by_key(|&m| near(m))
}

/// Seconds: "previous" skips a mark the counter is less than this past, so pressing it again
/// soon after a jump (which cues a moment before it plays) goes back another mark. The user
/// chose a second on the rig, 2026-09-26.
pub const PREV_SKIP_S: f64 = 1.0;

/// Where the mark buttons go from a position, as mark numbers (from 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MarkTargets {
    /// The previous mark; 0 is zero.
    pub prev: usize,
    /// The mark the counter is on ([`mark_near`]); 0 is none.
    pub here: usize,
    /// The next mark, past the one the counter is on; 0 is none (then the end of the take).
    pub next: usize,
}

/// The mark buttons' targets from pos, for locate and for the page's labels alike. marks are
/// sorted.
pub fn mark_targets(marks: &[i64], pos: i64, rate: u32) -> MarkTargets {
    let before = pos - (PREV_SKIP_S * rate as f64) as i64;
    let prev = marks.iter().rposition(|&m| m < before).map_or(0, |i| i + 1);
    let near = mark_near(marks, pos, rate);
    let here = near.and_then(|h| marks.iter().position(|&m| m == h)).map_or(0, |i| i + 1);
    let from = near.map_or(pos, |h| h.max(pos));
    let next = marks.iter().position(|&m| m > from).map_or(0, |i| i + 1);
    MarkTargets { prev, here, next }
}

/// The longest note on a mark ([`Command::MarkNote`]), in characters.
pub const NOTE_MAX: usize = 60;

/// A mark's note as it's kept: one line, its runs of spaces and control characters one space,
/// trimmed, at most [`NOTE_MAX`] characters.
pub fn clean_note(note: &str) -> String {
    let words: Vec<&str> =
        note.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect();
    words.join(" ").chars().take(NOTE_MAX).collect::<String>().trim_end().to_string()
}

/// A command for the deck. Tracks are 0-based.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Arm {
        track: u32,
        on: bool,
    },
    /// Every track; refused during REC. Off remembers the tracks that were armed, for Rearm,
    /// until the arms are next changed (by hand, by Rearm, or by ArmAll on).
    ArmAll {
        on: bool,
    },
    /// Arms exactly the tracks the last ArmAll off disarmed; refused under SAFE, during REC, and
    /// with none remembered.
    Rearm,
    /// Mutes or unmutes every track, at any time. Off remembers the tracks that were muted, for
    /// Remute, until the mutes are next changed (by hand, by Remute, or by MuteAll on).
    MuteAll {
        on: bool,
    },
    /// Mutes exactly the tracks the last MuteAll off unmuted; refused with none remembered.
    Remute,
    /// Auto input: armed tracks play from tape in PLAY, and their input in STOP and REC, as a
    /// tape deck's; off, an armed track is on its input always. Auto punch-in passes keep it
    /// either way.
    AutoInput {
        on: bool,
    },
    Transport {
        mode: Mode,
    },
    Rtz,
    ClearClip {
        track: u32,
    },
    ClearClips,
    /// Takes a track out of what PLAY sends, or puts it back, at once: the monitor mix or its
    /// own out. What's recorded is never touched.
    Mute {
        track: u32,
        on: bool,
    },
    Mark,
    /// Removes the mark the counter is on (within 0.1 s); only while stopped.
    Unmark,
    /// -1 the previous mark, +1 the next.
    Locate {
        dir: i32,
    },
    /// Moves the counter by `by_ms` (back if negative), not before zero nor past the end of the
    /// recording, where it stops as `locate` does. Rolling, it plays on from there; winding, it
    /// stops there. Refused during REC. For a control surface's knob, a few a second.
    Nudge {
        by_ms: i64,
    },
    /// A track's level (dB; [`MIX_OFF_DB`] and below is off, up to [`MIX_MAX_DB`]) or pan (−1 to
    /// 1) in mix `mix` (from 0), or both; at any time, REC included: it's only what's heard.
    MixSet {
        mix: u32,
        track: u32,
        #[serde(default)]
        db: Option<f64>,
        #[serde(default)]
        pan: Option<f64>,
    },
    /// A mix's output level, by its name (a mix following another included, `docs/monitor-page.md`):
    /// dB, [`MIX_OFF_DB`] and below is off, up to [`MIX_OUT_MAX_DB`]; at any time, REC included:
    /// it's only what's heard. On a Focusrite, the interface's own line volumes.
    MixOut {
        name: String,
        db: f64,
    },
    /// SOLO: the control room's mix hears the soloed tracks alone; at any time.
    Solo {
        track: u32,
        on: bool,
    },
    /// MONO: the control room's mix, and those following it, summed to mono, the same on both
    /// sides, (L+R)/2 (`docs/monitor.md`, "MONO"); at any time. Off at every engine start.
    Mono {
        on: bool,
    },
    /// On a Focusrite: an input that isn't a track's (by its source, `S/PDIF 1`), its level
    /// or pan in mix `mix`, or both, as [`Command::MixSet`]; at any time.
    InputSet {
        mix: u32,
        input: String,
        #[serde(default)]
        db: Option<f64>,
        #[serde(default)]
        pan: Option<f64>,
    },
    /// On a Focusrite: such an input muted in every mix, or not; at any time.
    InputMute {
        input: String,
        on: bool,
    },
    /// On a Focusrite, one of its own controls (`docs/interface.md`): an input's (from 1) INST,
    /// PAD or AIR, refused during REC; a 48V switch (`phantom`, the inputs it powers, with
    /// `on`), only while stopped; `persists`; the control room's DIM or MUTE, at any time.
    InterfaceSet {
        #[serde(default)]
        input: Option<u32>,
        #[serde(default)]
        inst: Option<bool>,
        #[serde(default)]
        pad: Option<bool>,
        #[serde(default)]
        air: Option<bool>,
        #[serde(default)]
        phantom: Option<String>,
        #[serde(default)]
        on: Option<bool>,
        #[serde(default)]
        persists: Option<bool>,
        #[serde(default)]
        dim: Option<bool>,
        #[serde(default)]
        mute: Option<bool>,
    },
    /// Moves, then plays or stops, as one command (the vi keys): refused whole during REC, so it
    /// can never punch out. To the end of the recording (`end`, or `next` with no mark ahead)
    /// it always stops. `mark` is the mark number (from 1) for `to` `mark`, and only for it.
    Go {
        to: Target,
        then: Then,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mark: Option<u32>,
    },
    /// TRIM (`docs/trim.md`): moves mark number `mark` (from 1) by `by_ms` (it stays 0.1 s
    /// from its neighbours, and within the recording; 0 leaves it), goes to it, and plays
    /// `ms` from it (the audition), then goes back to it, stopped; `ms` 0 only stops there. Any
    /// other move of the transport ends the audition. With `quiet`, it first moves the mark to
    /// the quiet near it (within 0.25 s, on the armed tracks). With `before`, the audition
    /// plays `ms` up to the mark instead, and stops on it. Refused during REC.
    Trim {
        mark: u32,
        by_ms: i64,
        ms: u32,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        before: bool,
    },
    /// Steps PRE: off, 5 s, 15 s, ROLL, off. Its first step freezes the in- and out-points from
    /// the counter; off releases them. Refused during REC.
    PunchPre,
    /// Starts an auto punch-in pass: needs PRE set, a track armed and SAFE off.
    Punch,
    /// Passes run with nothing recorded, or not.
    Rehearse {
        on: bool,
    },
    Safe {
        on: bool,
    },
    NewTake,
    /// Puts on a new reel, with an empty take on it (`docs/reel.md`): only while stopped.
    NewReel,
    /// A take's number.
    LoadTake {
        take: u32,
    },
    /// Takes back the loaded take's last recording (`docs/revert.md`): every file its last REC
    /// made, on every track, stays on the disk but plays no more and isn't exported. One level:
    /// only the latest recording made since the engine started, and only while stopped, with
    /// SAFE off.
    Revert,
    /// A page's strip cursor went to a track (`docs/keyboard.md`): the state carries it, for a
    /// control surface to go there too; at any time.
    SelectTrack {
        track: u32,
    },
    /// A track's name (from 0, as the other commands say tracks); at any time, REC included,
    /// since a name is never in a file's name while recording. Kept in the project's
    /// `names.txt`; `no_project` where there's none to keep it in.
    TrackName {
        track: u32,
        name: String,
    },
    /// A track's polarity (Ø): flipped, it's played inverted (the mixes and its own out, and
    /// the export), never recorded so; at any time, REC included: it's only what's heard.
    Phase {
        track: u32,
        on: bool,
    },
    /// The note on mark number `mark` (from 1) of the loaded take (`docs/screen.md`): one line,
    /// at most 60 characters, empty for none; at any time, REC included. Kept in the take's
    /// `notes.txt`, out in export's `marks.txt`. A TRIM or an UNMARK takes it along.
    MarkNote {
        mark: u32,
        text: String,
    },
    /// Scenes (`docs/screen.md`, "Scenes"), numbered 1 to [`SCENES`] and kept with the project:
    /// STORE keeps every mix's levels and pans (its tracks', and on a Focusrite its inputs'),
    /// and each output's level, over what the number held. At any time.
    SceneStore {
        n: u32,
    },
    /// Sets the mixes as scene n has them, through the same commands a hand would send; refused
    /// during REC (the performer would hear the cue change).
    SceneRecall {
        n: u32,
    },
    /// Empties scene n.
    SceneErase {
        n: u32,
    },
    /// TALK (`docs/screen.md`, "Talkback"): on a Focusrite with a talkback, switched on, as its
    /// own button does, or off; at any time. A client that switched it on and goes lets it go.
    Talk {
        on: bool,
    },
    /// Whether mix `mix` hears the talkback while TALK is on, kept in `dexter.yaml`; at any time.
    /// Never a mix that follows another (it isn't one of the engine's).
    TalkTo {
        mix: u32,
        on: bool,
    },
    /// TALK's level (dB, [`MIX_OFF_DB`] to [`MIX_MAX_DB`]): the mic's in every mix hearing the
    /// talkback while TALK is on, kept with the project; at any time.
    TalkLevel {
        db: f64,
    },
}

impl Command {
    const OPS: [&'static str; 42] = [
        "arm",
        "arm_all",
        "rearm",
        "mute_all",
        "remute",
        "auto_input",
        "transport",
        "rtz",
        "clear_clip",
        "clear_clips",
        "mute",
        "mark",
        "unmark",
        "locate",
        "nudge",
        "mix_set",
        "mix_out",
        "solo",
        "mono",
        "input_set",
        "input_mute",
        "interface_set",
        "go",
        "trim",
        "punch_pre",
        "punch",
        "rehearse",
        "safe",
        "new_take",
        "new_reel",
        "load_take",
        "revert",
        "select_track",
        "track_name",
        "phase",
        "mark_note",
        "scene_store",
        "scene_recall",
        "scene_erase",
        "talk",
        "talk_to",
        "talk_level",
    ];
}

/// Where [`Command::Go`] goes: the previous or next mark (as locate), zero, the end of the
/// recording, nowhere (to play or stop where the transport is, e.g. after winding), or a mark
/// by its number (the deck's list of marks, `docs/screen.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Prev,
    Next,
    Zero,
    End,
    Here,
    Mark,
}

/// What [`Command::Go`] does once there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    Play,
    Stop,
}

/// A request that isn't a deck command.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Control {
    /// Who the client is.
    Hello {
        role: Role,
    },
    /// The monitor mixes, with every track's level and pan in each.
    Mixes,
    /// On a Focusrite, its own controls (`docs/interface.md`).
    Interface,
    /// What each track records now, as its strip says it.
    Inputs,
    /// On a Focusrite, what the rig sets at the next start: each capture channel named (by
    /// number, as text: `{"9": "ADAT 1"}`)'s source (`Off` too), and the clock; written into the
    /// rig, the old file kept. Only while stopped.
    InterfaceSave {
        #[serde(default)]
        captures: BTreeMap<String, String>,
        #[serde(default)]
        clock: Option<String>,
        /// The rig's prints changed (`docs/monitor.md`, "Prints"): each output named, the input
        /// it's cabled to, or empty for none.
        #[serde(default)]
        prints: BTreeMap<String, String>,
    },
    /// The track a control surface is on (0-based), or none (null or left out), for the deck's
    /// page to mark; with the mix its fader plays (from 0), and on a Focusrite the interface's
    /// input it's on instead of a track (`docs/monitor.md`). The last said stands until the
    /// client that said it goes.
    SurfaceTrack {
        #[serde(default)]
        track: Option<u32>,
        #[serde(default)]
        mix: Option<u32>,
        #[serde(default)]
        input: Option<String>,
        /// The surface is open: plugged in and its port held, not only its program running (the
        /// page's FP light). Left out: not.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        open: bool,
    },
    /// Pushes, hz times a second; 0 stops them.
    Subscribe {
        hz: u32,
    },
    State,
    Takes,
    Status,
    /// Ends the engine; refused during REC without force.
    StopEngine {
        force: bool,
    },
    /// The rig as the engine found it at its start.
    Rig,
    /// Exports a take beside it (`docs/export.md`), on a thread of the engine's own; it waits
    /// whenever the transport rolls.
    Export {
        take: u32,
    },
    /// Stops the export under way, leaving nothing behind.
    ExportStop,
    /// Keeps a track's version of the loaded take, by the track's number. A stub: always refused
    /// (`docs/dev/PROPOSAL-tape.md`, "Holds").
    Hold {
        track: u32,
    },
    /// The project's settings, as `dexter.yaml` has them.
    Project,
    /// Writes settings into `dexter.yaml`, and applies the crossfade at once; only
    /// while stopped.
    ProjectSet {
        set: ProjectChange,
    },
    /// Winding as the user's settings now have it.
    SetWind {
        wind: WindSettings,
    },
    /// Every track in `dexter.yaml`, hidden ones too.
    Tracks,
    /// Writes the track list, only while stopped: the tracks there already, in their places,
    /// then any new ones. Offsets take effect at once; the rest at the next start.
    TracksSet {
        tracks: Vec<TrackEdit>,
    },
    /// Ends the engine as `stop_engine` does, then starts it again in the same process, the
    /// same way: only while stopped and not exporting. With measure, it measures the loopback
    /// afresh as it starts, not taking what was measured earlier at this start of JACK.
    RestartEngine {
        #[serde(default)]
        measure: bool,
    },
    /// Imports files uploaded into the project's `.import/` (by their names there, in order;
    /// `names` are as the user had them, for the log) onto consecutive tracks from track number
    /// `track`, at 0:00, into the loaded take or a new one. Only while stopped.
    Import {
        files: Vec<String>,
        #[serde(default)]
        names: Vec<String>,
        track: u32,
        #[serde(default)]
        new_take: bool,
    },
    /// Stops the import under way.
    ImportStop,
}

/// A cell of the patch bay by identity: its row's first port (full name) and size, then its
/// column's. It survives rebuilds that move rows around.
pub type PatchKey = (String, usize, String, usize);

/// A patch bay request (`docs/patchbay.md`). Each client has its own view and its own staged
/// edits; the names and undo are shared. Every one is answered with the client's matrix.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum PatchOp {
    /// The matrix, as this client's view shows it.
    Patch,
    /// Sets the view: every client's bundles (`all`), or only the interface's and Dexter's;
    /// and a cell to zoom into, port by port, or none.
    PatchView { all: bool, zoom: Option<PatchKey> },
    /// Stages what tapping the cell means, or unstages the edit it staged.
    PatchToggle { cell: PatchKey },
    /// Stages a sentence (`docs/remote-patch.md`): the cell's row to its column, a verb between
    /// them, as one staged line.
    PatchStage { cell: PatchKey, verb: PatchVerb },
    /// Unstages the matrix's `staged` line at this index.
    PatchUnstage { index: usize },
    /// Makes this client's staged edits. Edits that no longer apply (their ports are gone) stay
    /// staged. One that would make a loop (the matrix's `loops`, `docs/repatch.md`) is refused
    /// unless `anyway`.
    PatchApply {
        #[serde(default)]
        anyway: bool,
    },
    /// Drops this client's staged edits.
    PatchDrop,
    /// Reverses the latest change anyone applied.
    PatchUndo,
}

impl PatchOp {
    const OPS: [&'static str; 8] = [
        "patch",
        "patch_view",
        "patch_toggle",
        "patch_stage",
        "patch_unstage",
        "patch_apply",
        "patch_drop",
        "patch_undo",
    ];
}

/// A sentence's verb (`docs/remote-patch.md`): FROM TO TO connects, CUT disconnects, ONLY cuts
/// whatever else feeds TO and connects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatchVerb {
    To,
    Cut,
    Only,
}

/// A request about the takes on disk (`docs/utility.md`, "The trash"): the TAKES tab's keepers
/// and the trash. Every one is answered with the takes on disk and in the trash as they are
/// after it. Changes only while stopped, with no export or import under way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum TakeOp {
    /// The takes on disk and in the trash.
    TakeFiles,
    /// Marks a take as a keeper, which can't be trashed, or not.
    Keep { take: u32, on: bool },
    /// Moves takes into the project's trash: not the loaded take, nor a keeper.
    Trash { takes: Vec<u32> },
    /// Moves takes back out of the trash.
    Restore { takes: Vec<u32> },
    /// Deletes what's in the trash.
    EmptyTrash,
}

impl TakeOp {
    const OPS: [&'static str; 5] = ["take_files", "keep", "trash", "restore", "empty_trash"];
}

/// The takes on disk and in the trash, for the TAKES tab.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeFiles {
    pub takes: Vec<TakeFile>,
    pub trash: Vec<TakeFile>,
}

/// One take on disk.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TakeFile {
    pub id: u32,
    /// Frames, as it plays.
    pub length: i64,
    /// Everything in its directory.
    pub files: u64,
    pub bytes: u64,
    /// `never` exported beside it, `changed` since, or `current`: an export matches it.
    pub export: String,
    pub keeper: bool,
}

/// The patch bay as one client sees it: output bundles (rows) against input bundles (columns).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PatchMatrix {
    /// Every client's bundles, or only the interface's and Dexter's.
    pub all: bool,
    /// The cell zoomed into, while the zoom applies.
    pub zoom: Option<PatchKey>,
    pub rows: Vec<PatchAxis>,
    pub cols: Vec<PatchAxis>,
    /// A string per row, four characters per cell ([`PatchCell`]).
    pub cells: Vec<String>,
    /// The staged edits, in order.
    pub staged: Vec<PatchStaged>,
    /// Staged links out of view: links added, and links cut.
    pub unseen: (usize, usize),
    /// Bundles the view leaves out.
    pub hidden: usize,
    /// Track names that didn't make bundles, a zoom whose bundles are gone.
    pub problems: Vec<String>,
    pub can_undo: bool,
    /// The state's `patch` count this matrix was built at.
    pub count: u64,
    /// The loops this client's staged edits would make (`docs/repatch.md`): a line each, saying
    /// how something Dexter plays would come back into a track it records.
    #[serde(default)]
    pub loops: Vec<String>,
    /// The prints this client's staged edits would make (`docs/monitor.md`, "Prints"): a line
    /// each, "track 12 prints AUX 1 L (LINE 1 → Analogue 7)". Meant, so APPLY isn't refused.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub prints: Vec<String>,
}

impl PatchMatrix {
    /// Cell (r, c), or None past the edges.
    pub fn cell(&self, r: usize, c: usize) -> Option<PatchCell> {
        let s = self.cells.get(r)?.as_bytes().get(c * 4..c * 4 + 4)?;
        Some(PatchCell { now: s[0], after: s[1], change: s[2], tap: s[3] })
    }

    /// Cell (r, c)'s key.
    pub fn key(&self, r: usize, c: usize) -> Option<PatchKey> {
        let (row, col) = (self.rows.get(r)?, self.cols.get(c)?);
        Some((row.first.clone(), row.size, col.first.clone(), col.size))
    }
}

/// A row or column: one bundle.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PatchAxis {
    /// The client as shown: a short name for a long one.
    pub client: String,
    /// A track's name, or one made from the ports (`capture_1/2`).
    pub label: String,
    /// It's a track (a named bundle).
    pub track: bool,
    pub midi: bool,
    /// Its first port's full name, and how many ports.
    pub first: String,
    pub size: usize,
}

/// One cell as its four characters. States: `.` none, `#` full, `x` crossed, `+` partial, and a
/// space where the types differ. Change: `=` none, `+` links added, `-` cut, `*` both. Tap: `s`
/// stages, `u` unstages, `-` does nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PatchCell {
    pub now: u8,
    /// With the staged edits made.
    pub after: u8,
    pub change: u8,
    pub tap: u8,
}

/// A staged edit, as patch statements.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PatchStaged {
    /// `add`, `remove`, `mixed`, or `stale` (its ports are gone; it stays staged).
    pub mark: String,
    pub text: String,
    /// The line in the matrix's labels and the remote's verbs (`docs/remote-patch.md`):
    /// `Analogue 3 TO 1) Kick In`, `Analogue 3 ONLY 12) Vln · cuts Analogue 2`.
    #[serde(default)]
    pub words: String,
}

/// One request from a client.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Command(Command),
    Control(Control),
    Patch(PatchOp),
    Takes(TakeOp),
}

/// A value with every object's fields in the order of their names. serde_json sorts them itself,
/// unless something in the build has asked it to keep the file's order (`preserve_order`, as `db-core`
/// does): what's sent, and what a check says, is the same in either.
pub fn by_name(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut fields: Vec<_> = m.iter().collect();
            fields.sort_by_key(|(k, _)| k.as_str());
            fields.into_iter().map(|(k, v)| (k.clone(), by_name(v))).collect()
        }
        Value::Array(a) => a.iter().map(by_name).collect(),
        _ => v.clone(),
    }
}

impl Request {
    /// The request as a line, without its newline, its fields in the order of their names.
    pub fn encode(&self, id: Option<u64>) -> String {
        let mut v = match self {
            Request::Command(c) => serde_json::to_value(c),
            Request::Control(c) => serde_json::to_value(c),
            Request::Patch(p) => serde_json::to_value(p),
            Request::Takes(t) => serde_json::to_value(t),
        }
        .expect("requests always encode");
        if let (Some(id), Value::Object(m)) = (id, &mut v) {
            m.insert("id".into(), id.into());
        }
        by_name(&v).to_string()
    }

    /// A request line: its id, if it has one, and the request or why it isn't one.
    pub fn decode(line: &str) -> (Option<u64>, Result<Request, Refusal>) {
        let bad = |e: String| Refusal::BadRequest(e);
        let mut v: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => return (None, Err(bad(format!("not JSON: {e}")))),
        };
        let Value::Object(m) = &mut v else { return (None, Err(bad("a request is a JSON object".into()))) };
        let id = match m.remove("id") {
            None => None,
            Some(i) => match i.as_u64() {
                Some(i) => Some(i),
                None => return (None, Err(bad("id must be an unsigned integer".into()))),
            },
        };
        let op = m.get("op").and_then(Value::as_str);
        let r = if op.is_some_and(|op| Command::OPS.contains(&op)) {
            serde_json::from_value(v).map(Request::Command)
        } else if op.is_some_and(|op| PatchOp::OPS.contains(&op)) {
            serde_json::from_value(v).map(Request::Patch)
        } else if op.is_some_and(|op| TakeOp::OPS.contains(&op)) {
            serde_json::from_value(v).map(Request::Takes)
        } else {
            serde_json::from_value(v).map(Request::Control)
        };
        (id, r.map_err(|e| bad(e.to_string())))
    }
}

/// Everything the engine sends after the hello: a response (with `re`) or a push (without).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// The request's id, on a response to a request that had one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub re: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<Refusal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<State>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takes: Option<Vec<TakeInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub log: Option<LogLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<PatchMatrix>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rig: Option<Rig>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track_list: Option<TrackList>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take_files: Option<TakeFiles>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixes: Option<Vec<MixInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interface: Option<PanelInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inputs: Option<Vec<TrackInput>>,
    /// The answer to a request of the engine's own ([`Engine::extra`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra: Option<Value>,
}

impl Message {
    /// The message as a line, with its newline.
    pub fn line(&self) -> String {
        serde_json::to_string(self).expect("messages always encode") + "\n"
    }
}

/// Why the engine refused a request. It crosses the socket as `{"code":…,"text":…}`: clients act
/// on the code, and show the text as it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// ARM, ARM ALL or REC while SAFE is on.
    Safe,
    /// SAFE on during REC.
    SafeInRec,
    /// NewTake or LoadTake while the deck isn't stopped.
    Rolling,
    /// ARM ALL, RTZ, Locate, FF or REW during REC.
    Recording,
    /// REC while a locate winds.
    Locating,
    NoTrack,
    /// A mix that isn't there.
    NoMix,
    NoTake,
    NoMark,
    /// Unmark with no mark at the counter.
    NotOnMark,
    /// MARK past the end of the recording, outside REC.
    PastEnd,
    /// PUNCH with PRE off.
    NoPre,
    /// PUNCH with no track armed.
    NoneArmed,
    /// Rearm or Remute with nothing remembered.
    NothingRemembered,
    /// Revert with no recording to take back.
    NothingToRevert,
    /// PUNCH with ROLL, parked at or past the in-point.
    PastIn,
    /// FF at or past the end of the take, where there are no reels.
    EmptyTake,
    /// PLAY or FF where the reel's tape ends.
    TapeEnd,
    DiskFull,
    TakeFull,
    /// REC, PUNCH or an import onto fresh tape, with none left on the reel.
    ReelFull,
    /// NewReel where there are none (takes in memory).
    NoReel,
    /// new_reel with a take nothing is on, on a reel nothing is on: it would change nothing.
    ReelBlank,
    /// A request that doesn't decode, and why.
    BadRequest(String),
    /// The engine has as many clients as it takes.
    Busy,
    /// During REC, a patch change into an armed track's input.
    ArmedInput,
    /// An export while another is under way.
    Exporting,
    /// Stopping an export with none under way.
    NotExporting,
    /// A hold: only a stub so far.
    NotBuilt,
    /// An import while another is under way.
    Importing,
    /// Stopping an import with none under way.
    NotImporting,
    /// An export or a setting with no project on disk (takes in memory, the demo).
    NoProject,
    /// TRASH of the loaded take.
    LoadedTake,
    /// TRASH of a keeper.
    Keeper,
    /// EMPTY TRASH with nothing in it.
    TrashEmpty,
    /// The patch bay can't do it: bay's error kind (`pairing`, `type_mismatch`, …) and why.
    Patch {
        kind: String,
        text: String,
    },
    /// Anything else, shown as it is: a take that can't be loaded, a mark that couldn't be saved.
    Other(String),
}

impl Refusal {
    pub fn code(&self) -> &'static str {
        match self {
            Refusal::Safe => "safe_on",
            Refusal::SafeInRec => "safe_in_rec",
            Refusal::Rolling => "rolling",
            Refusal::Recording => "recording",
            Refusal::Locating => "locating",
            Refusal::NoTrack => "no_track",
            Refusal::NoMix => "no_mix",
            Refusal::NoTake => "no_take",
            Refusal::NoMark => "no_mark",
            Refusal::NotOnMark => "not_on_mark",
            Refusal::PastEnd => "past_end",
            Refusal::NoPre => "no_pre",
            Refusal::NoneArmed => "none_armed",
            Refusal::NothingRemembered => "nothing_remembered",
            Refusal::NothingToRevert => "nothing_to_revert",
            Refusal::PastIn => "past_in",
            Refusal::EmptyTake => "empty_take",
            Refusal::TapeEnd => "tape_end",
            Refusal::DiskFull => "disk_full",
            Refusal::TakeFull => "take_full",
            Refusal::ReelFull => "reel_full",
            Refusal::NoReel => "no_reel",
            Refusal::ReelBlank => "reel_blank",
            Refusal::BadRequest(_) => "bad_request",
            Refusal::Busy => "busy",
            Refusal::ArmedInput => "armed_input",
            Refusal::Exporting => "exporting",
            Refusal::NotExporting => "not_exporting",
            Refusal::NotBuilt => "not_built",
            Refusal::Importing => "importing",
            Refusal::NotImporting => "not_importing",
            Refusal::NoProject => "no_project",
            Refusal::LoadedTake => "loaded_take",
            Refusal::Keeper => "keeper",
            Refusal::TrashEmpty => "trash_empty",
            Refusal::Patch { .. } => "patch",
            Refusal::Other(_) => "other",
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Refusal::Safe => "SAFE is on",
            Refusal::SafeInRec => "SAFE can't interrupt a recording",
            Refusal::Rolling => "stop the deck first",
            Refusal::Recording => "not while recording",
            Refusal::Locating => "not while winding to a mark",
            Refusal::NoTrack => "no such track",
            Refusal::NoMix => "no such mix",
            Refusal::NoTake => "no such take",
            Refusal::NoMark => "no next mark",
            Refusal::NotOnMark => "no mark here",
            Refusal::PastEnd => "nothing recorded here to mark",
            Refusal::NoPre => "set PRE first",
            Refusal::NoneArmed => "arm a track first",
            Refusal::NothingRemembered => "nothing to bring back",
            Refusal::NothingToRevert => "no recording to revert",
            Refusal::PastIn => "park before the in-point",
            Refusal::EmptyTake => "nothing recorded to wind to",
            Refusal::TapeEnd => "the end of the reel",
            Refusal::DiskFull => "disk full",
            Refusal::TakeFull => "take is at maximum length",
            Refusal::ReelFull => "no tape left here: put on a new reel",
            Refusal::NoReel => "no reels here: the takes are in memory",
            Refusal::ReelBlank => "this reel is blank: there's nothing on it yet",
            Refusal::Busy => "the engine has as many clients as it takes",
            Refusal::ArmedInput => "not into an armed track while recording",
            Refusal::Exporting => "an export is under way",
            Refusal::NotExporting => "no export is under way",
            Refusal::NotBuilt => "holds aren't built yet: REVERT takes back the last recording",
            Refusal::Importing => "an import is under way",
            Refusal::NotImporting => "no import is under way",
            Refusal::NoProject => "no project on disk",
            Refusal::LoadedTake => "not the loaded take: load another first",
            Refusal::Keeper => "a keeper can't be trashed: unmark it first",
            Refusal::TrashEmpty => "the trash is empty",
            Refusal::BadRequest(s) | Refusal::Other(s) | Refusal::Patch { text: s, .. } => s,
        }
    }

    /// The patch bay's error kind, on a [`Refusal::Patch`].
    pub fn kind(&self) -> Option<&str> {
        match self {
            Refusal::Patch { kind, .. } => Some(kind),
            _ => None,
        }
    }

    fn from_parts(code: &str, text: String, kind: String) -> Refusal {
        match code {
            "safe_on" => Refusal::Safe,
            "safe_in_rec" => Refusal::SafeInRec,
            "rolling" => Refusal::Rolling,
            "recording" => Refusal::Recording,
            "locating" => Refusal::Locating,
            "no_track" => Refusal::NoTrack,
            "no_mix" => Refusal::NoMix,
            "no_take" => Refusal::NoTake,
            "no_mark" => Refusal::NoMark,
            "not_on_mark" => Refusal::NotOnMark,
            "past_end" => Refusal::PastEnd,
            "no_pre" => Refusal::NoPre,
            "none_armed" => Refusal::NoneArmed,
            "nothing_remembered" => Refusal::NothingRemembered,
            "nothing_to_revert" => Refusal::NothingToRevert,
            "past_in" => Refusal::PastIn,
            "empty_take" => Refusal::EmptyTake,
            "tape_end" => Refusal::TapeEnd,
            "disk_full" => Refusal::DiskFull,
            "take_full" => Refusal::TakeFull,
            "reel_full" => Refusal::ReelFull,
            "no_reel" => Refusal::NoReel,
            "reel_blank" => Refusal::ReelBlank,
            "bad_request" => Refusal::BadRequest(text),
            "busy" => Refusal::Busy,
            "armed_input" => Refusal::ArmedInput,
            "exporting" => Refusal::Exporting,
            "not_exporting" => Refusal::NotExporting,
            "not_built" => Refusal::NotBuilt,
            "importing" => Refusal::Importing,
            "not_importing" => Refusal::NotImporting,
            "no_project" => Refusal::NoProject,
            "loaded_take" => Refusal::LoadedTake,
            "keeper" => Refusal::Keeper,
            "trash_empty" => Refusal::TrashEmpty,
            "patch" => Refusal::Patch { kind, text },
            _ => Refusal::Other(text),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct RefusalWire {
    code: String,
    text: String,
    /// On a `patch` refusal only.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    kind: String,
}

impl Serialize for Refusal {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let kind = self.kind().unwrap_or_default().into();
        RefusalWire { code: self.code().into(), text: self.text().into(), kind }.serialize(s)
    }
}

impl<'de> Deserialize<'de> for Refusal {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Refusal, D::Error> {
        let w = RefusalWire::deserialize(d)?;
        Ok(Refusal::from_parts(&w.code, w.text, w.kind))
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

impl std::error::Error for Refusal {}

/// A client's slot in the engine.
pub type ClientId = usize;

/// The engine as its socket server sees it: the deck, with clients that each have their own
/// peaks and their own place in the log.
pub trait Engine: Send + Sync {
    /// A new client, or [`Refusal::Busy`].
    fn connect(&self, role: Role) -> Result<ClientId, Refusal>;
    /// Says who a client is, once it has.
    fn set_role(&self, id: ClientId, role: Role);
    /// The monitor mixes ([`Control::Mixes`]).
    fn mixes(&self) -> Result<Vec<MixInfo>, Refusal> {
        Err(Refusal::BadRequest("this engine has no mixes".into()))
    }
    /// A Focusrite's own controls ([`Control::Interface`]).
    fn interface(&self) -> Result<PanelInfo, Refusal> {
        Err(Refusal::Other(NO_PANEL.into()))
    }
    /// What the rig sets at the next start ([`Control::InterfaceSave`]).
    fn interface_save(
        &self,
        _captures: BTreeMap<String, String>,
        _clock: Option<String>,
        _prints: BTreeMap<String, String>,
    ) -> Result<(), Refusal> {
        Err(Refusal::Other(NO_PANEL.into()))
    }
    /// The track, mix and input a control surface is on, as client id says
    /// ([`Control::SurfaceTrack`]).
    fn surface_track(&self, _id: ClientId, _focus: SurfaceFocus) -> Result<(), Refusal> {
        Err(Refusal::BadRequest("this engine doesn't take a surface's track".into()))
    }
    fn disconnect(&self, id: ClientId);
    /// The deck's state as client id sees it. It resets that client's peaks; [`NO_CLIENT`] sees
    /// the state without any.
    fn state(&self, id: ClientId) -> State;
    fn takes(&self) -> Vec<TakeInfo>;
    /// Carries out a command, or says why not.
    fn command(&self, c: Command) -> Result<(), Refusal>;
    /// The log's lines after number `after`, and the number of the last line logged.
    fn log_since(&self, after: u64) -> (Vec<LogLine>, u64);
    /// Logs a line (not a warning).
    fn note(&self, text: &str);
    /// A patch bay request from client id, answered with its matrix.
    fn patch(&self, _id: ClientId, _op: PatchOp) -> Result<PatchMatrix, Refusal> {
        Err(no_patch_bay())
    }
    /// The rig as the engine found it at its start.
    fn rig(&self) -> Rig {
        Rig::default()
    }
    /// Starts exporting a take.
    fn export(&self, _take: u32) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Stops the export under way.
    fn export_stop(&self) -> Result<(), Refusal> {
        Err(Refusal::NotExporting)
    }
    /// Keeps a track's version of the loaded take. A stub, which no engine overrides yet.
    fn hold(&self, _track: u32) -> Result<(), Refusal> {
        Err(Refusal::NotBuilt)
    }
    /// The project's settings.
    fn project(&self) -> Result<ProjectInfo, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Writes settings into `dexter.yaml`.
    fn project_set(&self, _set: ProjectChange) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Sets how REW and FF gather speed.
    fn set_wind(&self, _wind: WindSettings) -> Result<(), Refusal> {
        Ok(())
    }
    /// What each track records now ([`Control::Inputs`]).
    fn inputs(&self) -> Result<Vec<TrackInput>, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Every track in `dexter.yaml`.
    fn tracks(&self) -> Result<TrackList, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Writes the track list.
    fn tracks_set(&self, _tracks: Vec<TrackEdit>) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Imports uploaded files.
    fn import(&self, _req: ImportRequest) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Stops the import under way.
    fn import_stop(&self) -> Result<(), Refusal> {
        Err(Refusal::NotImporting)
    }
    /// A request about the takes on disk: keepers and the trash.
    fn take_op(&self, _op: TakeOp) -> Result<TakeFiles, Refusal> {
        Err(Refusal::NoProject)
    }
    /// A request that isn't the protocol's, which an engine may add as its own (vkro's `period`):
    /// the whole of it, but for its `id`. Answered `ok`, or with what it asked for in the message's
    /// `extra`. None: not this engine's either, so it's refused as any unknown request is.
    fn extra(&self, _id: ClientId, _request: &Value) -> Option<Result<Option<Value>, Refusal>> {
        None
    }
}

/// The refusal from an engine or console without a patch bay.
pub fn no_patch_bay() -> Refusal {
    Refusal::Other("no patch bay here".into())
}

/// A client id that's never connected: its state has no peaks, and taking it resets nothing.
pub const NO_CLIENT: ClientId = usize::MAX;

/// The engine as one client sees it. The deck server and the terminal deck run on it, over the
/// socket or in-process.
pub trait Console: Send + Sync {
    fn hello(&self) -> Hello;
    /// The latest state, with the peaks since the previous call.
    fn state(&self) -> State;
    /// The state as it is now, asked for: what a command before it did is in it, where the latest
    /// pushed ([`Console::state`]) may be from before.
    fn state_now(&self) -> Result<State, Refusal> {
        Ok(self.state())
    }
    /// The log's lines since the previous call.
    fn log(&self) -> Vec<LogLine>;
    fn takes(&self) -> Vec<TakeInfo>;
    fn command(&self, c: Command) -> Result<(), Refusal>;
    /// A patch bay request, answered with this client's matrix.
    fn patch(&self, _op: PatchOp) -> Result<PatchMatrix, Refusal> {
        Err(no_patch_bay())
    }
    /// The rig as the engine found it at its start.
    fn rig(&self) -> Result<Rig, Refusal> {
        Err(Refusal::Other("no rig here".into()))
    }
    /// Starts exporting a take.
    fn export(&self, _take: u32) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Stops the export under way.
    fn export_stop(&self) -> Result<(), Refusal> {
        Err(Refusal::NotExporting)
    }
    /// The project's settings.
    fn project(&self) -> Result<ProjectInfo, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Writes settings into `dexter.yaml`.
    fn project_set(&self, _set: ProjectChange) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Sets how REW and FF gather speed.
    fn set_wind(&self, _wind: WindSettings) -> Result<(), Refusal> {
        Ok(())
    }
    /// What each track records now ([`Control::Inputs`]).
    fn inputs(&self) -> Result<Vec<TrackInput>, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Every track in `dexter.yaml`.
    fn tracks(&self) -> Result<TrackList, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Writes the track list.
    fn tracks_set(&self, _tracks: Vec<TrackEdit>) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// The monitor mixes ([`Control::Mixes`]).
    fn mixes(&self) -> Result<Vec<MixInfo>, Refusal> {
        Err(Refusal::BadRequest("this engine has no mixes".into()))
    }
    /// A Focusrite's own controls ([`Control::Interface`]).
    fn interface(&self) -> Result<PanelInfo, Refusal> {
        Err(Refusal::Other(NO_PANEL.into()))
    }
    /// What the rig sets at the next start ([`Control::InterfaceSave`]).
    fn interface_save(
        &self,
        _captures: BTreeMap<String, String>,
        _clock: Option<String>,
        _prints: BTreeMap<String, String>,
    ) -> Result<(), Refusal> {
        Err(Refusal::Other(NO_PANEL.into()))
    }
    /// Imports uploaded files (see [`Control::Import`]).
    fn import(&self, _req: ImportRequest) -> Result<(), Refusal> {
        Err(Refusal::NoProject)
    }
    /// Stops the import under way.
    fn import_stop(&self) -> Result<(), Refusal> {
        Err(Refusal::NotImporting)
    }
    /// A request about the takes on disk: keepers and the trash.
    fn take_op(&self, _op: TakeOp) -> Result<TakeFiles, Refusal> {
        Err(Refusal::NoProject)
    }
    /// Restarts the engine (see [`Control::RestartEngine`]).
    fn restart_engine(&self, _measure: bool) -> Result<(), Refusal> {
        Err(Refusal::Other("the engine runs inside this program: restart dexter to restart it".into()))
    }
    /// Says where a control surface is: its track, the mix its fader plays, and an interface
    /// input in place of a track ([`Control::SurfaceTrack`]), for the deck's page to mark.
    fn surface_track(&self, _focus: SurfaceFocus) -> Result<(), Refusal> {
        Err(Refusal::BadRequest("this engine doesn't take a surface's track".into()))
    }
}

/// How many of the log's latest lines a new client is given. A client of an engine's socket is
/// given the warnings from the engine's start before them, however far back they are.
pub const LOG_BACKLOG: u64 = 10;

/// A client in the same process as the engine: `dexter --sim`, and the tests.
pub struct InProcess {
    engine: Arc<dyn Engine>,
    hello: Hello,
    role: Role,
    id: ClientId,
    cursor: Mutex<u64>,
}

impl InProcess {
    pub fn connect(engine: Arc<dyn Engine>, hello: Hello, role: Role) -> Result<InProcess, Refusal> {
        let id = engine.connect(role)?;
        engine.note(&format!("{} connected", role.name()));
        let last = engine.log_since(u64::MAX).1;
        let cursor = Mutex::new(last.saturating_sub(LOG_BACKLOG));
        Ok(InProcess { engine, hello, role, id, cursor })
    }
}

impl Drop for InProcess {
    fn drop(&mut self) {
        self.engine.disconnect(self.id);
        self.engine.note(&format!("{} disconnected", self.role.name()));
    }
}

impl Console for InProcess {
    fn hello(&self) -> Hello {
        self.hello.clone()
    }

    fn state(&self) -> State {
        self.engine.state(self.id)
    }

    fn log(&self) -> Vec<LogLine> {
        let mut c = self.cursor.lock().unwrap_or_else(|e| e.into_inner());
        let (lines, last) = self.engine.log_since(*c);
        *c = last;
        lines
    }

    fn takes(&self) -> Vec<TakeInfo> {
        self.engine.takes()
    }

    fn command(&self, c: Command) -> Result<(), Refusal> {
        self.engine.command(c)
    }

    fn patch(&self, op: PatchOp) -> Result<PatchMatrix, Refusal> {
        self.engine.patch(self.id, op)
    }

    fn rig(&self) -> Result<Rig, Refusal> {
        Ok(self.engine.rig())
    }

    fn export(&self, take: u32) -> Result<(), Refusal> {
        self.engine.export(take)
    }

    fn export_stop(&self) -> Result<(), Refusal> {
        self.engine.export_stop()
    }

    fn project(&self) -> Result<ProjectInfo, Refusal> {
        self.engine.project()
    }

    fn project_set(&self, set: ProjectChange) -> Result<(), Refusal> {
        self.engine.project_set(set)
    }

    fn set_wind(&self, wind: WindSettings) -> Result<(), Refusal> {
        self.engine.set_wind(wind)
    }

    fn inputs(&self) -> Result<Vec<TrackInput>, Refusal> {
        self.engine.inputs()
    }

    fn tracks(&self) -> Result<TrackList, Refusal> {
        self.engine.tracks()
    }

    fn mixes(&self) -> Result<Vec<MixInfo>, Refusal> {
        self.engine.mixes()
    }

    fn surface_track(&self, focus: SurfaceFocus) -> Result<(), Refusal> {
        self.engine.surface_track(self.id, focus)
    }

    fn interface(&self) -> Result<PanelInfo, Refusal> {
        self.engine.interface()
    }

    fn interface_save(
        &self,
        captures: BTreeMap<String, String>,
        clock: Option<String>,
        prints: BTreeMap<String, String>,
    ) -> Result<(), Refusal> {
        self.engine.interface_save(captures, clock, prints)
    }

    fn tracks_set(&self, tracks: Vec<TrackEdit>) -> Result<(), Refusal> {
        self.engine.tracks_set(tracks)
    }

    fn import(&self, req: ImportRequest) -> Result<(), Refusal> {
        self.engine.import(req)
    }

    fn import_stop(&self) -> Result<(), Refusal> {
        self.engine.import_stop()
    }

    fn take_op(&self, op: TakeOp) -> Result<TakeFiles, Refusal> {
        self.engine.take_op(op)
    }
}

/// Where the engine listens by default: in the user's runtime directory, which only they can
/// reach.
pub fn socket_path() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("dexter.sock"),
        _ => {
            let tmp = std::env::var_os("TMPDIR")
                .filter(|d| !d.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp"));
            // The owner of /proc/self is the process's user.
            let uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(0);
            tmp.join(format!("dexter-{uid}.sock"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A track's input patched for the session (docs/repatch.md) is said against what's saved:
    /// another port, nothing, or as saved (left out).
    #[test]
    fn patched_inputs_marked() {
        let entry = |n: u32, input: &str, port: &str| TrackEntry {
            number: n,
            edit: TrackEdit { input: input.into(), ..TrackEdit::default() },
            port: port.into(),
            ..TrackEntry::default()
        };
        let mut l = TrackList {
            tracks: vec![
                entry(1, "1", "system:capture_1"),
                entry(2, "12", "system:capture_12"),
                entry(3, "none", ""),
                entry(4, "metro:click", ""),
            ],
            ..TrackList::default()
        };
        let now = [
            (1, "system:capture_1".to_string()),
            (2, "system:capture_3".to_string()),
            (3, String::new()),
            (4, String::new()),
        ];
        mark_patched(&mut l, &now);
        let p: Vec<Option<&str>> = l.tracks.iter().map(|t| t.patched.as_deref()).collect();
        assert_eq!(p, [None, Some("system:capture_3"), None, Some("")]);
    }

    #[test]
    fn mark_targets_follow_the_counter() {
        // At 100 frames a second: 0.1 s is 10 frames, 1 s is 100.
        let marks = [100, 300, 500];
        let t = |pos| mark_targets(&marks, pos, 100);
        assert_eq!(t(0), MarkTargets { prev: 0, here: 0, next: 1 });
        assert_eq!(t(150), MarkTargets { prev: 0, here: 0, next: 2 }, "0.5 s past 1: previous skips it");
        assert_eq!(t(201), MarkTargets { prev: 1, here: 0, next: 2 });
        assert_eq!(t(300), MarkTargets { prev: 1, here: 2, next: 3 }, "on 2");
        assert_eq!(t(295), MarkTargets { prev: 1, here: 2, next: 3 }, "just before 2: next skips it");
        assert_eq!(t(390), MarkTargets { prev: 1, here: 0, next: 3 }, "0.9 s past 2: previous skips it");
        assert_eq!(t(401), MarkTargets { prev: 2, here: 0, next: 3 });
        assert_eq!(t(500), MarkTargets { prev: 2, here: 3, next: 0 });
        assert_eq!(mark_targets(&[], 50, 100), MarkTargets::default());
    }

    #[test]
    fn every_command_crosses() {
        for c in [
            Command::Arm { track: 3, on: true },
            Command::ArmAll { on: true },
            Command::Transport { mode: Mode::Rew },
            Command::Rtz,
            Command::ClearClip { track: 2 },
            Command::ClearClips,
            Command::Mark,
            Command::Unmark,
            Command::Locate { dir: -1 },
            Command::Go { to: Target::Next, then: Then::Play, mark: None },
            Command::Go { to: Target::Here, then: Then::Stop, mark: None },
            Command::Go { to: Target::Mark, then: Then::Play, mark: Some(3) },
            Command::MarkNote { mark: 2, text: "chorus 2".into() },
            Command::SceneStore { n: 1 },
            Command::SceneRecall { n: 5 },
            Command::SceneErase { n: 2 },
            Command::Talk { on: true },
            Command::TalkTo { mix: 1, on: false },
            Command::TalkLevel { db: -6.0 },
            Command::Trim { mark: 2, by_ms: -50, ms: 550, quiet: false, before: false },
            Command::Trim { mark: 1, by_ms: 0, ms: 3000, quiet: true, before: true },
            Command::PunchPre,
            Command::Punch,
            Command::Rehearse { on: true },
            Command::Safe { on: true },
            Command::NewTake,
            Command::NewReel,
            Command::LoadTake { take: 7 },
            Command::Revert,
        ] {
            let line = Request::Command(c.clone()).encode(Some(9));
            assert_eq!(Request::decode(&line), (Some(9), Ok(Request::Command(c))), "{line}");
        }
    }

    #[test]
    fn every_control_crosses() {
        for c in [
            Control::Hello { role: Role::Tty },
            Control::Subscribe { hz: 30 },
            Control::State,
            Control::Takes,
            Control::Status,
            Control::StopEngine { force: true },
        ] {
            let line = Request::Control(c.clone()).encode(None);
            assert_eq!(Request::decode(&line), (None, Ok(Request::Control(c))), "{line}");
        }
    }

    #[test]
    fn every_patch_op_crosses() {
        let key: PatchKey = ("sim:capture_1".into(), 2, "dexter:in_01".into(), 1);
        for p in [
            PatchOp::Patch,
            PatchOp::PatchView { all: true, zoom: None },
            PatchOp::PatchView { all: false, zoom: Some(key.clone()) },
            PatchOp::PatchToggle { cell: key.clone() },
            PatchOp::PatchStage { cell: key.clone(), verb: PatchVerb::To },
            PatchOp::PatchStage { cell: key.clone(), verb: PatchVerb::Cut },
            PatchOp::PatchStage { cell: key, verb: PatchVerb::Only },
            PatchOp::PatchUnstage { index: 2 },
            PatchOp::PatchApply { anyway: false },
            PatchOp::PatchApply { anyway: true },
            PatchOp::PatchDrop,
            PatchOp::PatchUndo,
        ] {
            let line = Request::Patch(p.clone()).encode(Some(2));
            assert_eq!(Request::decode(&line), (Some(2), Ok(Request::Patch(p))), "{line}");
        }
        assert_eq!(
            Request::Patch(PatchOp::PatchToggle { cell: ("a:1".into(), 1, "b:1".into(), 2) }).encode(None),
            r#"{"cell":["a:1",1,"b:1",2],"op":"patch_toggle"}"#
        );
        match Request::decode(r#"{"op":"patch_toggle","cell":["a:1",1]}"#).1 {
            Err(Refusal::BadRequest(_)) => {}
            r => panic!("{r:?}"),
        }
        assert_eq!(
            Request::decode(r#"{"op":"patch_stage","cell":["a:1",1,"b:1",2],"verb":"only"}"#).1,
            Ok(Request::Patch(PatchOp::PatchStage {
                cell: ("a:1".into(), 1, "b:1".into(), 2),
                verb: PatchVerb::Only
            }))
        );
        for bad in [
            r#"{"op":"patch_stage","cell":["a:1",1,"b:1",2],"verb":"from"}"#,
            r#"{"op":"patch_stage","cell":["a:1",1,"b:1",2]}"#,
            r#"{"op":"patch_unstage","index":-1}"#,
        ] {
            match Request::decode(bad).1 {
                Err(Refusal::BadRequest(_)) => {}
                r => panic!("{bad}: {r:?}"),
            }
        }
    }

    #[test]
    fn patch_cells() {
        let m = PatchMatrix {
            rows: vec![PatchAxis { first: "a:1".into(), size: 2, ..PatchAxis::default() }],
            cols: vec![PatchAxis { first: "b:1".into(), size: 1, ..PatchAxis::default() }; 2],
            cells: vec!["#.-s.#+u".into()],
            ..PatchMatrix::default()
        };
        assert_eq!(m.cell(0, 1), Some(PatchCell { now: b'.', after: b'#', change: b'+', tap: b'u' }));
        assert_eq!((m.cell(0, 2), m.cell(1, 0)), (None, None));
        assert_eq!(m.key(0, 1), Some(("a:1".into(), 2, "b:1".into(), 1)));
    }

    #[test]
    fn requests_as_sent() {
        assert_eq!(Request::Control(Control::State).encode(Some(1)), r#"{"id":1,"op":"state"}"#);
        assert_eq!(
            Request::Command(Command::Arm { track: 0, on: true }).encode(None),
            r#"{"on":true,"op":"arm","track":0}"#
        );
        assert_eq!(
            Request::Command(Command::Transport { mode: Mode::Play }).encode(None),
            r#"{"mode":"play","op":"transport"}"#
        );
    }

    #[test]
    fn decodes_strictly() {
        let bad = |line: &str| match Request::decode(line).1 {
            Err(Refusal::BadRequest(_)) => {}
            r => panic!("{line}: {r:?}"),
        };
        bad(r#"{"op":"arm","track":2}"#); // every field is required
        bad(r#"{"op":"arm","track":2,"on":true,"colour":"red"}"#);
        bad(r#"{"op":"Arm","track":2,"on":true}"#);
        bad(r#"{"op":"arm","Track":2,"on":true}"#);
        bad(r#"{"op":"arm","track":-1,"on":true}"#);
        bad(r#"{"op":"transport","mode":"warp"}"#);
        bad(r#"{"op":"transport","mode":2}"#);
        bad(r#"{"op":"launch"}"#);
        bad(r#"{"op":"state","id":-3}"#);
        bad("[1]");
        bad("nope");
        assert_eq!(Request::decode(r#"{"op":"rtz","id":4}"#), (Some(4), Ok(Request::Command(Command::Rtz))));
    }

    #[test]
    fn take_ops_round_trip() {
        for t in [
            TakeOp::TakeFiles,
            TakeOp::Keep { take: 3, on: true },
            TakeOp::Trash { takes: vec![2, 4] },
            TakeOp::Restore { takes: vec![2] },
            TakeOp::EmptyTrash,
        ] {
            let line = Request::Takes(t.clone()).encode(Some(5));
            assert_eq!(Request::decode(&line), (Some(5), Ok(Request::Takes(t))), "{line}");
        }
        assert_eq!(
            Request::Takes(TakeOp::Trash { takes: vec![2] }).encode(None),
            r#"{"op":"trash","takes":[2]}"#
        );
        assert!(matches!(Request::decode(r#"{"op":"trash","take":2}"#).1, Err(Refusal::BadRequest(_))));
        let m = Message {
            take_files: Some(TakeFiles {
                takes: vec![TakeFile { id: 1, export: "current".into(), ..TakeFile::default() }],
                trash: vec![],
            }),
            ..Message::default()
        };
        assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
        for r in [Refusal::LoadedTake, Refusal::Keeper, Refusal::TrashEmpty] {
            let m = Message { err: Some(r), ..Message::default() };
            assert_eq!(serde_json::from_str::<Message>(&m.line()).unwrap(), m);
        }
    }

    #[test]
    fn refusals_cross_with_codes() {
        let m = Message { re: Some(3), err: Some(Refusal::Safe), ..Message::default() };
        assert_eq!(m.line(), "{\"re\":3,\"err\":{\"code\":\"safe_on\",\"text\":\"SAFE is on\"}}\n");
        let back: Message = serde_json::from_str(&m.line()).unwrap();
        assert_eq!(back, m);
        let p = Message {
            err: Some(Refusal::Patch { kind: "pairing".into(), text: "no".into() }),
            ..Message::default()
        };
        assert_eq!(p.line(), "{\"err\":{\"code\":\"patch\",\"text\":\"no\",\"kind\":\"pairing\"}}\n");
        assert_eq!(serde_json::from_str::<Message>(&p.line()).unwrap(), p);
        let other: Message =
            serde_json::from_value(json!({"err":{"code":"new_one","text":"a new refusal"}})).unwrap();
        assert_eq!(other.err, Some(Refusal::Other("a new refusal".into())));
    }

    #[test]
    fn messages_leave_out_what_they_dont_carry() {
        assert_eq!(
            Message { re: Some(1), ok: true, ..Message::default() }.line(),
            "{\"re\":1,\"ok\":true}\n"
        );
        let push = Message { log: Some(LogLine::default()), ..Message::default() };
        assert_eq!(push.line(), "{\"log\":{\"time\":\"\",\"warn\":false,\"text\":\"\"}}\n");
    }

    #[test]
    fn state_names() {
        let s = State { tracks: vec![Track::default()], ..State::default() };
        let v = serde_json::to_value(&s).unwrap();
        assert_eq!(v["mode"], "stop");
        assert_eq!(
            v["tracks"][0],
            json!({"armed": false, "recording": false, "peak_db": 0.0, "clipped": false, "muted": false})
        );
        assert!(v["health"].get("engine_down").is_none(), "set by clients, never sent");
    }

    #[test]
    fn hello_text() {
        let h = Hello { rate: 88200, format: "24-bit".into(), ..Hello::default() };
        assert_eq!(h.rate_text(), "88.2 kHz · 24-bit");
        let h = Hello { rate: 48000, format: "24-bit".into(), ..Hello::default() };
        assert_eq!((h.rate_text().as_str(), h.frames_to_ns(24000)), ("48 kHz · 24-bit", 500_000_000));
    }

    /// `source` is one more field of a track, so the protocol's still 5: an engine from before it
    /// says nothing of it, and a client from before it passes it by.
    #[test]
    fn a_tracks_source_is_an_addition() {
        let old = r#"{"armed":true,"recording":false,"peak_db":-18.0,"clipped":false,"muted":false}"#;
        let t: Track = serde_json::from_str(old).unwrap();
        assert_eq!(t.source, None);
        assert_eq!(serde_json::to_string(&t).unwrap(), old);
        for (source, word) in
            [(PlayedFrom::Input, "input"), (PlayedFrom::Tape, "tape"), (PlayedFrom::Silent, "silent")]
        {
            let t = Track { source: Some(source), ..t.clone() };
            assert_eq!(serde_json::to_value(&t).unwrap()["source"], word);
        }
        let newer = old.replace('}', r#","something_new":1}"#);
        assert_eq!(serde_json::from_str::<Track>(&newer).unwrap(), t, "a field it doesn't know");
    }
}
