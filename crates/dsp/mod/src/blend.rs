//! How a unit here shares what's heard between the sound as it came and what it makes of it.

use dsp_control::{RAMP_S, Ramp, retarget, samples};

/// How a mix is shared.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Share {
    /// The two powers add up to 1: for what doesn't line up with the sound. Half and half is `1/√2` each,
    /// to the bit.
    Power,
    /// The two gains do: for what does, and cancels it.
    Gain,
}

/// The sound as it came in and what's made of it, each at a gain that ramps in amplitude.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Blend {
    share: Share,
    dry: Ramp,
    wet: Ramp,
}

/// Both gains at a sample.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gains {
    dry: f64,
    wet: f64,
}

impl Share {
    fn gains(self, percent: f64) -> (f64, f64) {
        let m = percent / 100.0;
        match self {
            Share::Power => (libm::sqrt(1.0 - m), libm::sqrt(m)),
            Share::Gain => (1.0 - m, m),
        }
    }
}

impl Blend {
    pub fn new(share: Share, percent: f64, rate: f64) -> Blend {
        let (dry, wet) = share.gains(percent);
        let over = samples(RAMP_S, rate);
        Blend { share, dry: Ramp::new(dry, over), wet: Ramp::new(wet, over) }
    }

    pub fn jump(&mut self, percent: f64) {
        let (dry, wet) = self.share.gains(percent);
        self.dry.jump(dry);
        self.wet.jump(wet);
    }

    pub fn set(&mut self, percent: f64) {
        let (dry, wet) = self.share.gains(percent);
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
