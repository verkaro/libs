//! Drive's curves (2026-12-19, written here, for futz's Drive; `BRIEF-futz-drive.md`, step D1): the
//! memoryless functions a sample is bent through, and the antiderivative of each, which first-order
//! anti-aliasing (ADAA) will average over (the unit itself is step D2).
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
//!
//! The odd curves are odd to the bit, `f(−x) = −f(x)`, which is what keeps their even harmonics at
//! the floor. `hard` and `fold` return `x` itself below the knee. `k` must be above 0.

pub mod curve;
