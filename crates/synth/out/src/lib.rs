//! What's between an instrument's sound and its outputs: so far a soft [`ceiling`]. It was
//! mogi's engine's, moved here 2026-12-14 for solana, which was to have one too.
//!
//! No state: it runs a sample at a time on JACK's thread and gives the same bits on every
//! machine.

use synth_ladder::fast::tanh;

/// Where the ceiling starts to lean in, short of full scale.
pub const FROM: f64 = 0.85;

/// Nothing past full scale: `v` as it is up to [`FROM`] either way, then bending toward 1,
/// which it never reaches. It's a shaper, not a limiter: what's over is rounded, sample by
/// sample, and so changes its tone.
#[inline]
pub fn ceiling(v: f64) -> f64 {
    let room = 1.0 - FROM;
    let over = v.abs() - FROM;
    if over <= 0.0 { v } else { (FROM + room * tanh(over / room)).copysign(v) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_short_of_it_is_untouched() {
        for v in [0.0, -0.0, 1e-300, 0.5, -0.5, FROM, -FROM] {
            assert_eq!(ceiling(v).to_bits(), v.to_bits(), "{v}");
        }
    }

    #[test]
    fn what_is_past_it_bends_toward_full_scale_and_never_gets_there() {
        let mut last = FROM;
        for i in 1..=10_000 {
            let v = FROM + f64::from(i) * 0.001;
            let out = ceiling(v);
            assert!(out >= last && out < 1.0 && out <= v, "{v}: {out}");
            assert_eq!(ceiling(-v), -out);
            last = out;
        }
        // No corner: just past the start it's as steep as below it.
        assert!((ceiling(FROM + 1e-4) - (FROM + 1e-4)).abs() < 1e-8);
    }
}
