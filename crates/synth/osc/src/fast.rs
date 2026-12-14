//! `2^x` from plain arithmetic: a pitch in octaves made a frequency, once a sample or more,
//! the same bits on every machine and with no table.

use std::f64::consts::LN_2;

/// `2^x`, to better than 1 part in 10^9. `x` is held to ±1000.
#[inline]
pub fn exp2(x: f64) -> f64 {
    let x = if x.is_nan() { 0.0 } else { x.clamp(-1000.0, 1000.0) };
    let n = (x + 0.5).floor();
    // e^t for |t| <= ln 2 / 2, by its series to t^9: multiplies only, as this is run often.
    const C: [f64; 8] = [
        1.0 / 2.0,
        1.0 / 6.0,
        1.0 / 24.0,
        1.0 / 120.0,
        1.0 / 720.0,
        1.0 / 5_040.0,
        1.0 / 40_320.0,
        1.0 / 362_880.0,
    ];
    let t = (x - n) * LN_2;
    let [c2, c3, c4, c5, c6, c7, c8, c9] = C;
    let p =
        1.0 + t * (1.0 + t * (c2 + t * (c3 + t * (c4 + t * (c5 + t * (c6 + t * (c7 + t * (c8 + t * c9))))))));
    p * f64::from_bits(((1023 + n as i64) as u64) << 52)
}
