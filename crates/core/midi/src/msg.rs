//! The messages as bytes. Values are masked to what a byte can say (`key & 0x7F`, `ch & 0x0F`).

/// A note off with the usual release velocity, 64.
pub fn note_off(ch: u8, key: u8) -> [u8; 3] {
    note_off_vel(ch, key, 0x40)
}

pub fn note_off_vel(ch: u8, key: u8, vel: u8) -> [u8; 3] {
    [0x80 | (ch & 0x0F), key & 0x7F, vel & 0x7F]
}

pub fn note_on(ch: u8, key: u8, vel: u8) -> [u8; 3] {
    [0x90 | (ch & 0x0F), key & 0x7F, vel & 0x7F]
}

pub fn poly_pressure(ch: u8, key: u8, v: u8) -> [u8; 3] {
    [0xA0 | (ch & 0x0F), key & 0x7F, v & 0x7F]
}

pub fn control(ch: u8, cc: u8, v: u8) -> [u8; 3] {
    [0xB0 | (ch & 0x0F), cc & 0x7F, v & 0x7F]
}

pub fn program(ch: u8, p: u8) -> [u8; 2] {
    [0xC0 | (ch & 0x0F), p & 0x7F]
}

pub fn pressure(ch: u8, v: u8) -> [u8; 2] {
    [0xD0 | (ch & 0x0F), v & 0x7F]
}

/// 0 to 16383, 8192 the middle.
pub fn bend(ch: u8, value: u16) -> [u8; 3] {
    [0xE0 | (ch & 0x0F), (value & 0x7F) as u8, ((value >> 7) & 0x7F) as u8]
}

pub fn all_sound_off(ch: u8) -> [u8; 3] {
    control(ch, 120, 0)
}

pub fn all_notes_off(ch: u8) -> [u8; 3] {
    control(ch, 123, 0)
}

/// Song Position Pointer, in sixteenth notes from the start.
pub fn song_position(sixteenths: u16) -> [u8; 3] {
    [0xF2, (sixteenths & 0x7F) as u8, ((sixteenths >> 7) & 0x7F) as u8]
}

/// Sent 24 times a quarter note.
pub const CLOCK: [u8; 1] = [0xF8];
pub const START: [u8; 1] = [0xFA];
pub const CONTINUE: [u8; 1] = [0xFB];
pub const STOP: [u8; 1] = [0xFC];
