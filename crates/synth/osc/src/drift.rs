//! An oscillator's slow wander: a value from −1 to 1 that eases between random points, two
//! such at unlike paces so it doesn't come round. A pure function of the seed, the voice and the
//! time, so it's the same at any block size.

use core_rng::draw;

/// The paces, points a second, and each one's share.
const LAYERS: [(f64, f64); 2] = [(0.37, 0.7), (2.3, 0.3)];

#[derive(Clone, Copy, Debug)]
pub struct Drift {
    seed: u64,
    voice: u64,
    n: u64,
    rate: f64,
}

impl Drift {
    pub fn new(seed: u64, voice: u64, rate: f64) -> Drift {
        Drift { seed, voice, n: 0, rate }
    }

    /// The wander now, then on by a sample.
    #[inline]
    pub fn advance(&mut self) -> f64 {
        let t = self.n as f64 / self.rate;
        self.n += 1;
        let mut v = 0.0;
        for (what, (pace, share)) in LAYERS.iter().enumerate() {
            let at = t * pace;
            let k = at.floor();
            let f = at - k;
            let point = |k: u64| 2.0 * draw(self.seed, self.voice, k, what as u64) - 1.0;
            let (a, b) = (point(k as u64), point(k as u64 + 1));
            v += share * (a + (b - a) * (f * f * (3.0 - 2.0 * f)));
        }
        v
    }
}
