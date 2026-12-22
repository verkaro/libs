//! The hold, as pure functions: a value taken `hz` times a second and kept until the next.
//!
//! Value `k` is taken at `k · rate / hz` samples, which is hardly ever a whole number. A caller
//! goes sample by sample: [`Place::after`] says which value is held there, and where that's a new
//! one, [`Place::ago`] says how long before this sample it was taken, [`value`] reads the sound at
//! that instant, and [`edge`] is what the jump adds to this sample and the one before.
//!
//! **Counted in hertz.** How far a hold is into its value is kept as `past`, which grows by `hz` a
//! sample and wraps at `rate`. For rates in whole hertz every step of that is exact, so the place
//! worked out from a sample's number and the place counted up to it are the same bits.

#[cfg(test)]
mod tests;

/// Where a hold is at a sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    /// The number of the value held.
    pub k: u64,
    /// How far into it: `hz` for each sample since it was taken, 0 up to `rate`.
    pub past: f64,
}

impl Place {
    /// The place `n` samples on, at `hz` values a second and `rate` samples a second. From
    /// `Place::default()`, the place of sample `n` of the sound. Worked out and not counted, so
    /// it's the same however the samples come. `hz` must be above 0 and no more than `rate`.
    #[inline]
    pub fn after(self, n: u64, hz: f64, rate: f64) -> Place {
        let past = self.past + n as f64 * hz;
        let mut turns = libm::floor(past / rate);
        // The division may round up to a whole number it hasn't reached.
        if turns * rate > past {
            turns -= 1.0;
        }
        Place { k: self.k + turns as u64, past: past - turns * rate }
    }

    /// The next sample's place, counted: for a rate that's moving.
    #[inline]
    pub fn next(self, hz: f64, rate: f64) -> Place {
        let past = self.past + hz;
        if past >= rate { Place { k: self.k + 1, past: past - rate } } else { Place { k: self.k, past } }
    }

    /// At the first sample to hold a value, how long before it the value was taken, in samples:
    /// 0 to 1.
    #[inline]
    pub fn ago(self, hz: f64) -> f64 {
        (self.past / hz).min(1.0)
    }
}

/// The sound `ago` of a sample before `now`, on a straight line from the sample before, `was`.
#[inline]
pub fn value(was: f64, now: f64, ago: f64) -> f64 {
    now + (was - now) * ago
}

/// What a jump of `h`, `ago` of a sample before a sample, adds to the sample before it and to that
/// sample, the staircase's own values being the old one and the new: the two-sample polyBLEP
/// (Välimäki and others), the polynomial `synth-osc`'s jumps use.
#[inline]
pub fn edge(h: f64, ago: f64) -> (f64, f64) {
    let left = 1.0 - ago;
    (0.5 * h * ago * ago, -0.5 * h * left * left)
}
