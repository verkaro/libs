//! `2^x` from plain arithmetic: a pitch in octaves made a frequency, once a sample or more,
//! the same bits on every machine and with no table.

use std::f64::consts::LN_2;

/// `2^x`, to better than 1 part in 10^9. `x` is held to ±1000.
#[inline]
pub fn exp2(x: f64) -> f64 {
    let x = if x.is_nan() { 0.0 } else { x.clamp(-1000.0, 1000.0) };
    let n = (x + 0.5).floor();
    // e^t for |t| <= ln 2 / 2, by its series to t^9.
    let t = (x - n) * LN_2;
    let p = 1.0
        + t * (1.0
            + t / 2.0
                * (1.0
                    + t / 3.0
                        * (1.0
                            + t / 4.0
                                * (1.0
                                    + t / 5.0
                                        * (1.0
                                            + t / 6.0
                                                * (1.0 + t / 7.0 * (1.0 + t / 8.0 * (1.0 + t / 9.0))))))));
    p * f64::from_bits(((1023 + n as i64) as u64) << 52)
}
