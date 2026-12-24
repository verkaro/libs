//! Crush: a sound held at a lower rate and rounded to fewer steps (2026-12-21, written here, for
//! futz's Crush; `BRIEF-futz-crush.md`, steps C1 and C2). [`quantize`] and [`hold`] are its two
//! halves as pure functions; [`Crush`] is the unit (2026-12-24).
//!
//! **Up to 4×, the hold, back down.** Each value is rounded as the hold takes it, a converter's
//! order. With the hold off, each sample is rounded after the round trip, so what comes out is one of
//! the law's levels exactly.
//!
//! - **Late by [`LATENCY`] samples,** whatever is on, and not by a pure delay (`dsp-resample::twice`).
//!   The dry side of `mix` takes the same trip.
//! - **From the sample's number.** The hold's edges and the dither depend on where a sample is in the
//!   sound, so any block size gives the same bits, and [`Crush::start_at`] gives a part the whole's.
//! - **Live-safe.** Nothing allocates. One or two channels, each with dither of its own.
//!
//! - [`quantize`]: the rounding. Three laws, linear, μ-law and A-law (G.711's formulas, not its
//!   tables), 1 to 16 bits, and triangular dither drawn by the held value's number.
//! - [`hold`]: the hold. Which value is held at a sample, worked out from the sample's number;
//!   how long ago, between samples, it was taken; and what its edge adds to the samples either
//!   side so that it sounds from there and not from the sample grid (polyBLEP).
//!
//! The hold's images and aliases and the rounding's error are the effect. The host's own sample
//! grid showing through isn't, and the edges between samples are what keep it out.
//!
//! Every transcendental goes through `libm` and there's no `mul_add`, so the bits are the same on
//! every machine (`specs/shared.md`).

pub mod hold;
pub mod quantize;
mod unit;

pub use unit::{Crush, LATENCY, Readouts, Settings, controls};
