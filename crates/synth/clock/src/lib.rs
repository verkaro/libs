//! What a modular rack counts with (2026-12-22, for lunchbox, a modular synth on the command line;
//! the family's `BRIEF-lunchbox-libs.md`, step S5): an [`Edge`] finds where a signal goes high or
//! low, a [`Pulse`] makes a trigger, a [`Divide`] lets every so many through, and a [`Stepper`]
//! walks a sequence's stages.
//!
//! **A gate** is a signal that's 0 or 1, read high from [`HIGH`] up and low again from [`LOW`] down.
//! Any signal can be read as one, and noise smaller than the gap between the two marks can't make it
//! chatter. `Edge` is the one reader of that: the others take a `bool`, true in the sample where
//! something happened, which is its `rose.is_some()`.
//!
//! **There's no clock here.** A pulse from `synth-osc`, a cycling `synth_env::slope`, MIDI's clock
//! (`core-midi`) and JACK's transport each already are one:
//!
//! ```
//! use synth_clock::{Dir, Divide, Edge, Pulse, Stepper};
//!
//! let (mut edge, mut half) = (Edge::default(), Divide::new(2, 0));
//! let (mut steps, mut trigger) = (Stepper::new(4, Dir::Pendulum), Pulse::new(48_000.0));
//! let mut heard = Vec::new();
//! for n in 0..48_000 {
//!     let clock = f64::from(u8::from(n % 6_000 < 3_000)); // eight to the second
//!     let beat = half.next(edge.next(clock).rose.is_some());
//!     let stage = steps.next(beat, false);
//!     let _gate = trigger.next(beat, -10.0); // 2^-10 s, about 1 ms
//!     if beat {
//!         heard.push(stage);
//!     }
//! }
//! assert_eq!(heard, [0, 1, 2, 3]);
//! ```
//!
//! **The first edge is the first beat.** After it's made or reset, a divider lets the first edge
//! through and a stepper's first clock plays its first stage, so a clock and what counts it start
//! together, and a reset that comes in the same sample as a clock does the same.
//!
//! Each is called once a sample, and keeps only where it is, so the block size can't matter.
//! Nothing allocates, so it may run on JACK's thread.
//!
//! Written here, not moved.

pub mod divide;
mod edge;
pub mod pulse;
pub mod stepper;
#[cfg(test)]
mod tests;

pub use divide::Divide;
pub use edge::{Edge, Edges, HIGH, LOW};
pub use pulse::Pulse;
pub use stepper::{Dir, STAGES, Stepper};
