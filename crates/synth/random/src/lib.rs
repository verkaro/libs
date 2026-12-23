//! A modular rack's source of uncertainty (2026-12-22, for lunchbox, a modular synth on the command
//! line; the family's `BRIEF-lunchbox-libs.md`, step S6): a [`Hold`] keeps what a signal was when a
//! gate came, a [`Stored`] draws a random value at each edge, a [`Quantized`] draws one of so many
//! levels, and a [`Fluctuating`] wanders from each to the next. After what a Buchla 266 is commonly
//! said to do.
//!
//! ```
//! use synth_clock::Edge;
//! use synth_random::{Fluctuating, Hold, Mode, Stored};
//!
//! let (mut edge, mut hold) = (Edge::default(), Hold::new(Mode::Sample));
//! let (mut pitch, mut drift) = (Stored::new(1, 0), Fluctuating::new(1, 1, 48_000.0));
//! for n in 0..48_000 {
//!     let clock = f64::from(u8::from(n % 6_000 < 3_000)); // eight to the second
//!     let beat = edge.next(clock).rose.is_some();
//!     let _step = pitch.next(beat, 0.5); // a new one each beat, mostly small
//!     let wander = drift.next(beat, 0.0, -3.0); // on its way to one, 125 ms each
//!     let _stairs = hold.next(wander, clock); // where it was at each beat
//! }
//! ```
//!
//! **Random, and the same each time.** A value depends only on the seed, the voice and how many edges
//! came before it (`core_rng::draw`), so a recipe that keeps its seed plays the same values again, at
//! any block size. The three random parts draw the same values from the same seed and voice: a
//! `Quantized` is its `Stored` rounded, a `Fluctuating` is on its way to it. Two that should differ
//! need a voice each.
//!
//! **Before the first edge** each gives 0. What it's told about a value (its spread, its levels) is read
//! when the value is drawn, so a change waits for the next edge.
//!
//! `Hold` reads a gate itself, since it may follow one while it's high. The others take a `bool`, true
//! in the sample where the edge is, as the rest of `synth-clock` does.
//!
//! Each is called once a sample. Nothing allocates, so it may run on JACK's thread.
//!
//! Written here, not moved.

pub mod fluctuating;
pub mod hold;
pub mod quantized;
pub mod stored;
#[cfg(test)]
mod tests;

pub use fluctuating::Fluctuating;
pub use hold::{Hold, Mode};
pub use quantized::Quantized;
pub use stored::Stored;
