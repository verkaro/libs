//! Several mics in one room, one of them the **anchor**: what noise they share, and how much of the
//! anchor's could be cancelled with the rest without touching the voice. Written for moldymike,
//! 2026-12-19 (its `BRIEF-moldymike.md`, step 3, the measuring), from the
//! textbook forms and its `reference/array_reference.py`; the cleaning the same day, step 4; the room's tail 2026-12-20, step 6.
//!
//! - [`listen`]: every mic's sound as spectra in step ([`Listen`]), and what they have in common
//!   ([`Covariance`]), over a stretch or forgetting as it goes. A live meter and a report on a file
//!   are the same code.
//! - [`reach`]: from a covariance, the [`coherence`](reach::coherence), the [`ceiling`](reach::ceiling),
//!   the **reach** with its limit on stray ([`settle`]), and what each mic is worth.
//! - [`align`]: each mic's delay, polarity and level against the anchor, from a voice.
//! - [`arrival`]: each mic's distance and the level of its direct sound alone, from a looped sweep.
//! - [`voice`]: how the voice reaches each mic, from somebody talking, from a room print, or both.
//! - [`clean`]: the noise taken out of the anchor: one fixed filter a take ([`Filter`]), run over it
//!   ([`Run`](clean::Run)).
//! - [`tail`]: what the room goes on saying after the voice, taken off the anchor in the same pass
//!   ([`Tail`]).
//! - [`witness`]: what came off in the take's own pauses, which the filter never learned from, and
//!   whether the noise has changed.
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
pub mod clean;
pub mod listen;
pub mod matrix;
pub mod reach;
pub mod tail;
pub mod voice;
pub mod witness;

#[cfg(test)]
mod tests;

pub use clean::{Filter, Settings};
pub use dsp_stft::Complex;
pub use listen::{Covariance, Listen};
pub use reach::{Settled, settle};
pub use tail::Tail;
pub use voice::{Phrases, Print};
pub use witness::Witness;

/// A ratio of powers as dB.
pub(crate) fn db(ratio: f64) -> f64 {
    10.0 * libm::log10(ratio)
}
