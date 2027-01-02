//! What every unit does to a sample or a block besides its own work. Moved here from `dsp-mod`
//! 2027-01-02, for `dsp-echo`; the older units had [`settle`] written out.

use core_units::gain_to_db_floored;

/// What's smaller than this is nothing (`specs/shared.md`): far under hearing, far over the denormals.
pub const FLUSH: f64 = 1e-200;

/// What goes round and round, dying away, would sink into denormals, which are slow to reckon with.
#[inline]
pub fn settle(v: f64) -> f64 {
    if v.abs() < FLUSH { 0.0 } else { v }
}

/// The largest in and out of a block.
#[derive(Clone, Copy, Debug, Default)]
pub struct Peaks {
    pub input: f64,
    pub output: f64,
}

impl Peaks {
    #[inline]
    pub fn see(&mut self, x: &[f64], y: &[f64]) {
        self.input = x.iter().fold(self.input, |m, v| m.max(v.abs()));
        self.output = y.iter().fold(self.output, |m, v| m.max(v.abs()));
    }

    /// In and out, dB.
    pub fn db(self) -> (f64, f64) {
        (gain_to_db_floored(self.input), gain_to_db_floored(self.output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_too_small_is_nothing_and_the_rest_is_left() {
        for v in [1e-201, -1e-201, f64::MIN_POSITIVE, 0.0] {
            assert_eq!(settle(v), 0.0);
        }
        for v in [FLUSH, -FLUSH, 1e-30, 1.0, -2.5] {
            assert_eq!(settle(v).to_bits(), v.to_bits());
        }
    }

    #[test]
    fn peaks_are_the_largest_either_way_up() {
        let mut p = Peaks::default();
        assert!(p.db().0 < -290.0, "silence is the floor, not minus infinity: {:?}", p.db());
        p.see(&[0.1, -0.5], &[0.0, 0.0]);
        p.see(&[0.2, 0.3], &[-1.0, 0.5]);
        assert_eq!((p.input, p.output), (0.5, 1.0));
        assert_eq!(p.db().1, 0.0);
    }
}
