//! Standard MIDI Files, types 0 and 1, read and written. Written here, 2026-12-14, for midl.
//!
//! Everything read is kept: every event with its delta, every meta event, SysEx, the header's
//! extra bytes and chunks that aren't tracks. A file that keeps to the standard and writes its
//! numbers at their shortest comes back byte for byte, running status included. One that
//! doesn't (a padded number, running status carried across a meta event, a wrong track count
//! in the header) comes back with the same events, written properly.
//!
//! Only bytes here: a tool reads and writes the file itself (`core-keep`).

use std::fmt;

use core_midi::Short;

mod read;
mod write;

#[cfg(test)]
mod tests;

pub const TRACK_NAME: u8 = 0x03;
pub const END_OF_TRACK: u8 = 0x2F;
pub const TEMPO: u8 = 0x51;
pub const TIME_SIGNATURE: u8 = 0x58;

/// A whole file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Smf {
    /// 0, one track; or 1, tracks played together.
    pub format: u16,
    /// The header's division, as it is: ticks a quarter note, or SMPTE if the top bit is set.
    pub division: u16,
    /// Header bytes past the six the standard has.
    pub header_extra: Vec<u8>,
    pub chunks: Vec<Chunk>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Chunk {
    Track(Vec<Event>),
    /// A chunk that isn't `MTrk`.
    Other {
        id: [u8; 4],
        data: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    /// Ticks since the event before.
    pub delta: u32,
    pub body: Body,
    /// Written without its status byte, where the standard allows that.
    pub running: bool,
}

impl Event {
    pub fn new(delta: u32, body: Body) -> Event {
        Event { delta, body, running: false }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// A channel message.
    Channel(Short),
    /// What follows `F0` and the length, its closing `F7` if the file has one.
    SysEx(Vec<u8>),
    /// What follows `F7` and the length: a SysEx carried on, or any bytes to send.
    Escape(Vec<u8>),
    Meta {
        kind: u8,
        data: Vec<u8>,
    },
}

impl Body {
    pub fn end_of_track() -> Body {
        Body::Meta { kind: END_OF_TRACK, data: Vec::new() }
    }

    /// Microseconds a quarter note, as `core_midi::Tempo` holds it.
    pub fn tempo(us: u32) -> Body {
        Body::Meta { kind: TEMPO, data: us.to_be_bytes()[1..].to_vec() }
    }

    pub fn track_name(name: &str) -> Body {
        Body::Meta { kind: TRACK_NAME, data: name.as_bytes().to_vec() }
    }

    /// The microseconds a quarter, if this is a tempo.
    pub fn as_tempo(&self) -> Option<u32> {
        match self {
            Body::Meta { kind: TEMPO, data } => match data[..] {
                [a, b, c] => Some(u32::from_be_bytes([0, a, b, c])),
                _ => None,
            },
            _ => None,
        }
    }
}

/// What's wrong with a file, and the byte it's at (for a file being written, 0).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub at: usize,
    pub what: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (at byte {})", self.what, self.at)
    }
}

impl std::error::Error for Error {}

impl Smf {
    /// Ticks a quarter note; `None` for a file timed in SMPTE frames.
    pub fn ticks_per_quarter(&self) -> Option<u16> {
        (self.division & 0x8000 == 0 && self.division > 0).then_some(self.division)
    }

    pub fn tracks(&self) -> impl Iterator<Item = &[Event]> {
        self.chunks.iter().filter_map(|c| match c {
            Chunk::Track(t) => Some(t.as_slice()),
            Chunk::Other { .. } => None,
        })
    }
}

/// A track's events with their ticks from its start.
pub fn timed(track: &[Event]) -> impl Iterator<Item = (u64, &Body)> {
    track.iter().scan(0u64, |at, e| {
        *at += u64::from(e.delta);
        Some((*at, &e.body))
    })
}

/// A track from events at ticks from its start, which must be in order; an error if they
/// aren't, or if two are further apart than a file can say.
pub fn from_timed(events: impl IntoIterator<Item = (u64, Body)>) -> Result<Vec<Event>, Error> {
    let mut last = 0;
    let bad = |what: &str| Error { at: 0, what: what.into() };
    events
        .into_iter()
        .map(|(at, body)| {
            let delta = at.checked_sub(last).ok_or_else(|| bad("events out of order"))?;
            last = at;
            let delta = u32::try_from(delta).ok().filter(|&d| d <= write::VLQ_MAX);
            Ok(Event::new(delta.ok_or_else(|| bad("too long between two events"))?, body))
        })
        .collect()
}
