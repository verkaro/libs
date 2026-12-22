//! Crush: a sound held at a lower rate and rounded to fewer steps (2026-12-21, written here, for
//! futz's Crush; `BRIEF-futz-crush.md`, step C1). So far the pieces, as pure functions; the unit
//! over them is step C2.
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
//! Every transcendental goes through `libm`, there's no `mul_add`, and nothing keeps a state, so
//! the bits are the same on every machine and at any block size (`specs/shared.md`).

pub mod hold;
pub mod quantize;
