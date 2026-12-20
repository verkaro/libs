//! Several mics in one room, one of them the **anchor**: what noise they share, and how much of the
//! anchor's could be cancelled with the rest without touching the voice. Written for moldymike,
//! 2026-12-19 (its `BRIEF-moldymike.md`, step 3, the measuring; the cleaning is step 4), from the
//! textbook forms and its `reference/array_reference.py`.
//!
//! - [`listen`]: every mic's sound as spectra in step ([`Listen`]), and what they have in common
//!   ([`Covariance`]), over a stretch or forgetting as it goes. A live meter and a report on a file
//!   are the same code.
//! - [`reach`]: from a covariance, the [`coherence`](reach::coherence), the [`ceiling`](reach::ceiling),
//!   the **reach** with its limit on stray ([`settle`]), and what each mic is worth.
//! - [`align`]: each mic's delay, polarity and level against the anchor, from a voice.
//! - [`arrival`]: each mic's distance and the level of its direct sound alone, from a looped sweep.
//! - [`matrix`]: the solver under it: Cholesky to some hundreds, a Hermitian matrix's eigenvectors to
//!   sixteen or so.
//!
//! **Conventions.** The anchor is mic 0. A covariance is row by row, `[i·n + j]` the mean of
//! `xᵢ·x̄ⱼ`. A voice is how it reaches each mic at one frequency, against the anchor or not: only the
//! ratios count. Weights `w` make `Σ w̄ⱼ·xⱼ`.
//!
//! Nothing here runs on JACK's thread. The same input gives the same bits from the same build on the
//! same machine, as `realfft` picks its code when it runs.

pub mod align;
pub mod arrival;
pub mod listen;
pub mod matrix;
pub mod reach;

#[cfg(test)]
mod tests;

pub use dsp_stft::Complex;
pub use listen::{Covariance, Listen};
pub use reach::{Settled, settle};

/// A ratio of powers as dB.
pub(crate) fn db(ratio: f64) -> f64 {
    10.0 * libm::log10(ratio)
}
