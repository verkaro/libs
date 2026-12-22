//! A pitch in octaves, 0.0 at A 440 Hz, and the other ways it's said.

use synth_osc::fast::exp2;

/// Where a pitch of 0.0 is, Hz.
pub const A: f64 = 440.0;

/// Buchla's volts to an octave.
pub const BUCHLA_V: f64 = 1.2;

/// A pitch's frequency, to better than 1 part in 10^9 ([`exp2`]'s), quick enough for every
/// sample.
#[inline]
pub fn hz(octaves: f64) -> f64 {
    A * exp2(octaves)
}

/// A frequency's pitch: −∞ for 0 Hz, and not a number under it, as the arithmetic gives.
#[inline]
pub fn octaves(hz: f64) -> f64 {
    libm::log2(hz / A)
}

/// Buchla's volts as octaves. Which pitch 0 V plays is the oscillator's to say.
#[inline]
pub fn from_buchla(volts: f64) -> f64 {
    volts / BUCHLA_V
}

/// Octaves as Buchla's volts.
#[inline]
pub fn to_buchla(octaves: f64) -> f64 {
    BUCHLA_V * octaves
}
