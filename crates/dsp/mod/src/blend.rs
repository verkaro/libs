//! What every unit here does at its ends: the mix, the crossfade in and out, and the peaks.

use core_units::gain_to_db_floored;
use dsp_control::{RAMP_S, Ramp, samples};

/// The sound as it came in and what's made of it, each at a gain that ramps in amplitude. Their powers add
/// up to 1, since the two don't line up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blend {
    dry: Ramp,
    wet: Ramp,
}

/// Both gains at a sample.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gains {
    dry: f64,
    wet: f64,
}

/// Half and half is `1/√2` each, to the bit.
fn shares(percent: f64) -> (f64, f64) {
    let m = percent / 100.0;
    (libm::sqrt(1.0 - m), libm::sqrt(m))
}

impl Blend {
    pub fn new(percent: f64, rate: f64) -> Blend {
        let (dry, wet) = shares(percent);
        let over = samples(RAMP_S, rate);
        Blend { dry: Ramp::new(dry, over), wet: Ramp::new(wet, over) }
    }

    pub fn jump(&mut self, percent: f64) {
        let (dry, wet) = shares(percent);
        self.dry.jump(dry);
        self.wet.jump(wet);
    }

    pub fn set(&mut self, percent: f64) {
        let (dry, wet) = shares(percent);
        retarget(&mut self.dry, dry);
        retarget(&mut self.wet, wet);
    }

    pub fn done(&self) -> bool {
        self.dry.done() && self.wet.done()
    }

    #[inline]
    pub fn advance(&mut self) -> Gains {
        Gains { dry: self.dry.advance(), wet: self.wet.advance() }
    }
}

impl Gains {
    /// All of one is that one to the bit. Equal shares are taken of the sum, as solana's chorus takes
    /// them, which rounds otherwise than a share of each.
    #[inline]
    pub fn of(self, dry: f64, wet: f64) -> f64 {
        if self.wet == 0.0 {
            self.dry * dry
        } else if self.dry == 0.0 {
            self.wet * wet
        } else if self.dry == self.wet {
            self.dry * (dry + wet)
        } else {
            self.dry * dry + self.wet * wet
        }
    }
}

/// A new target, if it is one: the one it has already would start the ramp again.
pub(crate) fn retarget(ramp: &mut Ramp, to: f64) {
    if to != ramp.target() {
        ramp.retarget(to);
    }
}

/// A crossfade's sample, `t` of the way from one to the other; there, that one to the bit.
#[inline]
pub(crate) fn fade(from: f64, to: f64, t: f64) -> f64 {
    if t == 1.0 { to } else { (1.0 - t) * from + t * to }
}

/// The largest in and out of a block.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Peaks {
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
