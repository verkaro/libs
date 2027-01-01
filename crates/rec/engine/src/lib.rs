//! Recording itself, as far as it's worked out from the samples: what the audio callback does
//! ([`rt`]), the rings either side of it ([`rings()`]), the reading ahead ([`feeder`]), and the punches: what each
//! track records of what was captured, and where it goes in the take ([`tracks`]).
//!
//! **There's no JACK in it.** A recorder has a client of its own, whose callback calls
//! [`rt::Rt`] with the ports' buffers, and threads of its own for the rest. So it's tested with
//! no server.
//!
//! From Dexter's `crates/jack`, 2026-12-31, for vkro's recorder to be the same one
//! (`VENDORED.md`). The `docs/` its comments name are Dexter's.

pub mod feeder;
mod rings;
pub mod rt;
pub mod tracks;

pub use rings::{Capture, Playback, Sizes, rings};
