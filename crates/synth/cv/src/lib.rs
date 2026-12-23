//! A modular rack's plain arithmetic (2026-12-22, for lunchbox, a modular synth on the command
//! line; the family's `BRIEF-lunchbox-libs.md`, step S1): a [`Vca`] by a law, a mixer
//! ([`mix`]), an attenuverter ([`scale`]) and an [`offset`], [`ring`] and [`am`], [`pitch`] in
//! octaves and as Hz or Buchla's volts, and a pitch [`quantize`]d to a scale.
//!
//! **The signals** are the ones all of lunchbox's parts take: an `f64` each sample. Audio and a
//! control signal that swings both ways are about ±1, one that doesn't is 0 to 1, and a pitch is
//! in octaves, 0.0 at A 440 Hz, as mogi's keys are.
//!
//! Every function is called once a sample and keeps nothing between calls, so the block size
//! can't matter, and any argument may move every sample. Plain arithmetic and `libm`, the same
//! bits on every machine; nothing allocates, so it may run on JACK's thread.
//!
//! [`ring`] is two signals multiplied. An effect with a carrier of its own is `dsp`'s to have.
//!
//! Written here, not moved.

pub mod mixer;
pub mod pitch;
mod quantize;
#[cfg(test)]
mod tests;
pub mod vca;

pub use mixer::mix;
pub use quantize::{CHROMATIC, MAJOR, Mode, quantize};
pub use vca::{Law, Vca};

use dsp_control::{Channels, Facts};

/// What everything here is, for a chain or a rack: each sample worked out from itself, now, with nothing
/// kept. Two sounds multiplied ([`ring`], [`am`], a [`Vca`] driven by one) make their sums, which fold back
/// past half the rate: at twice the rate heard, no two that can be heard do.
pub const FACTS: Facts = Facts { channels: Channels::One, ..Facts::THROUGH };

/// An attenuverter: `x` turned down by `s`, and upside down when `s` is under 0. `s` is held to
/// −1 to 1.
#[inline]
pub fn scale(x: f64, s: f64) -> f64 {
    x * s.clamp(-1.0, 1.0)
}

/// `x` moved by `o`.
#[inline]
pub fn offset(x: f64, o: f64) -> f64 {
    x + o
}

/// Ring modulation: the sums and differences of what's in the two, and neither of them.
#[inline]
pub fn ring(a: f64, b: f64) -> f64 {
    a * b
}

/// Amplitude modulation: `x` whole where `m` is 1, half at 0, silent at −1. `x` itself stays in
/// the sound, which [`ring`] takes out.
#[inline]
pub fn am(x: f64, m: f64) -> f64 {
    x * (0.5 + 0.5 * m)
}
