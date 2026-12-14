//! One whole message of up to three bytes: all but SysEx.

use std::fmt;

use crate::{Midi, Parser};

/// A complete message with its status byte, `Copy`, so it can cross a ring or sit in a track.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Short {
    bytes: [u8; 3],
    len: u8,
}

impl Short {
    /// `b` as one whole message, as JACK hands them over. `None` for SysEx (and a lone `F7`),
    /// for data with no status, the wrong length, or a data byte above `7F`.
    pub fn from_bytes(b: &[u8]) -> Option<Short> {
        let status = *b.first()?;
        let len = match status {
            0x00..=0x7F | 0xF0 | 0xF7 => return None,
            0xC0..=0xDF | 0xF1 | 0xF3 => 2,
            0x80..=0xEF | 0xF2 => 3,
            _ => 1,
        };
        if b.len() != len || b[1..].iter().any(|&d| d >= 0x80) {
            return None;
        }
        let mut bytes = [0; 3];
        bytes[..len].copy_from_slice(b);
        Some(Short { bytes, len: len as u8 })
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.len as usize]
    }

    pub fn status(&self) -> u8 {
        self.bytes[0]
    }

    /// Its channel, if it's a channel message.
    pub fn channel(&self) -> Option<u8> {
        (self.status() < 0xF0).then(|| self.status() & 0x0F)
    }

    /// The same message on another channel; a system message is left as it is.
    pub fn on_channel(mut self, ch: u8) -> Short {
        if self.status() < 0xF0 {
            self.bytes[0] = (self.bytes[0] & 0xF0) | (ch & 0x0F);
        }
        self
    }

    /// As a [`Midi`]. It allocates for a system message.
    pub fn to_midi(self) -> Midi {
        match Parser::default().feed(self.as_bytes()).pop() {
            Some(m) => m,
            None => Midi::System(self.as_bytes().to_vec()),
        }
    }
}

impl fmt::Debug for Short {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Short({})", crate::hex(self.as_bytes()))
    }
}
