//! A room measured by a sine sweep played in it and recorded there (moved into the suite from
//! dexter-place's `crates/measure`, 2026-11-29, `VENDORED.md`, for irma-sweep).
//!
//! - [`sweep`]: the sweep, exponential (Farina's), as a function of time ([`Sweep`]), and the
//!   file that's played in a room ([`Plan`]): a tone to set the gain by, then the sweeps.
//! - [`deconvolve`]: the family's one deconvolution ([`Inverse`]), by dividing in the frequency
//!   domain. `analyze-bench`'s responses are cut from it too.
//! - [`make`]: the IR from a recording of a [`Plan`]: the sweeps found, takes told apart, the
//!   clocks' difference measured and taken out, the sweeps averaged, and from three sweeps on,
//!   a click or a door left out only where it is (`slices.rs`). A [`Take`] holds
//!   its IR **uncut, at its level against the sweep**, with its onset, its cut and its range as
//!   numbers. [`Take::trimmed`] makes the cut, on the way out.
//! - [`check`]: a take judged, OK, LOOK or REDO, line by line, with the reason and what to do.
//!
//! **How true it is** is measured on synthetic rooms known exactly (`src/accuracy.rs`, which
//! pins it). With no noise and a clean speaker the uncut IR is within −90 dB of its room from
//! 30 Hz to 18 kHz, the clocks 50 ppm apart or not. What's left in a real room is its noise, and
//! the speaker's distortion where the room rings longer than the second harmonic comes ahead
//! ([`make::harmonic_lead`]: 1 s on a 10 s sweep). The trimmed IR is further off, about
//! −40 dB, all of it low: the cut takes what the band's low edge rings ahead of the onset.
//!
//! No files are read or written here: a recording is its channels, `&[Vec<f32>]`, and its rate.
//! What's written, where, and what's said beside it are the tool's.
//!
//! The same recording, plan and mics make the same bits from the same build. `realfft` chooses a
//! SIMD path when it runs, so bits aren't promised between machines (as `analyze-bands` says).

pub mod check;
pub mod deconvolve;
pub mod make;
mod slices;
pub mod sweep;

pub use deconvolve::{Inverse, band};
pub use make::{Found, Mics, Take, Trimmed, harmonic_lead, lead, make};
pub use sweep::{Plan, Sweep};

#[cfg(test)]
mod accuracy;
#[cfg(test)]
mod tests;
