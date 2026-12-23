//! Drive: a sound bent through a curve (2026-12-19, written here, for futz's Drive;
//! `BRIEF-futz-drive.md`, steps D1 and D2). [`curve`] holds the curves as pure functions;
//! [`Drive`] is the unit.
//!
//! **Up to 8×, the curve, back down, Output.** Four voicings: soft, lopsided, hard, fold. Every
//! one is normalized, slope 1 at 0, so a quiet sound passes as it came and the knee sits about
//! `drive` dB under full scale: turning it up bends more of the sound and never lifts the rest.
//!
//! - **Aliasing.** The curve is worked at eight times the rate, between `dsp-resample`'s half-bands,
//!   and each sample is the curve's average over the line from the last one (first-order
//!   antiderivative anti-aliasing), which is what a hard clip's corners and a fold's need. The
//!   factor is fixed, never a setting.
//! - **Late by [`LATENCY`] samples,** and not by a pure delay: the half-bands' phase isn't linear, so
//!   it doesn't null against its source. The dry side of `mix` takes the same trip, so the two
//!   blend without combing.
//! - **DC.** Only lopsided makes any, and only lopsided has a blocker (2 Hz, over its whole
//!   output), so the symmetric curves keep the input's own phase at the bottom.
//! - **Live-safe, and the same bits** at any block size and on any machine (`specs/shared.md`).
//!   Nothing allocates; nothing is random. One or two channels, each on its own.
//!
//! # The curves
//!
//! All four are normalized: slope 1 at 0, so a quiet signal passes as it came. `k` is the drive
//! as a gain, `10^(dB/20)`, and the knee sits near `1/k`. Every transcendental goes through
//! `libm` and no `mul_add` is used, so the bits are the same on every machine (`specs/shared.md`).
//!
//! - [`curve::soft`]: `tanh(k·x) / k`. Odd.
//! - [`curve::offset_tanh`]: the same worked off centre by `b`, `(tanh(k(x+b)) − tanh(kb)) / (k(1 − tanh²(kb)))`,
//!   zero at 0. It is the FET's stage in `dsp-dynamics` and solana's BBD overload, moved here with
//!   the same operations in the same order, so both keep their bits. Drive's *lopsided* voicing
//!   is this curve with `b = β/k`, so the bias `β = k·b` means the same at any drive.
//! - [`curve::hard`]: a clip at `±1/k`. Odd.
//! - [`curve::fold`]: a triangle fold at `±1/k`, period `4/k`. Odd.
//! - [`curve::sine_fold`]: `sin(k·x) / k`, a fold with no corners, turning at `±π/(2k)`. Odd. None of
//!   Drive's voicings: it's `synth-fold`'s (2026-12-22, for lunchbox).
//!
//! [`curve::average`] is the averaging, for any curve with its antiderivative: Drive's and
//! `synth-fold`'s both.
//!
//! The odd curves are odd to the bit, `f(−x) = −f(x)`, which is what keeps their even harmonics at
//! the floor. `hard` and `fold` return `x` itself below the knee. `k` must be above 0.

pub mod curve;
mod unit;

pub use unit::{Drive, LATENCY, Readouts, Settings, Voicing, controls};
