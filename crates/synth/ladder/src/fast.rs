//! `tan` and `tanh` from plain arithmetic: once a sample and five times a sample, the same bits
//! on every machine and with no table.

use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

/// `tanh x`, to 6 parts in a million: Lambert's continued fraction, held past ±6.1.
#[inline]
pub fn tanh(x: f64) -> f64 {
    let x = x.clamp(-6.1, 6.1);
    let s = x * x;
    x * (34_459_425.0 + s * (4_729_725.0 + s * (135_135.0 + s * (990.0 + s))))
        / (34_459_425.0 + s * (16_216_200.0 + s * (945_945.0 + s * (13_860.0 + s * 45.0))))
}

/// `tan x` for `x` from 0 up to (not at) π/2, to about 1 part in 10^9.
#[inline]
pub fn tan(x: f64) -> f64 {
    if x > FRAC_PI_4 { 1.0 / near(FRAC_PI_2 - x) } else { near(x) }
}

/// Lambert's continued fraction for `tan`, good up to π/4.
#[inline]
fn near(x: f64) -> f64 {
    let s = x * x;
    x * (135_135.0 - s * (17_325.0 - s * (378.0 - s)))
        / (135_135.0 - s * (62_370.0 - s * (3_150.0 - s * 28.0)))
}
