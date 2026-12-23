//! A two-pole state-variable filter (2026-12-22, for lunchbox, a modular synth on the command line;
//! the family's `BRIEF-lunchbox-libs.md`, step S7): low, band, high and notch at once, from one
//! memory, its cutoff and its Q free to move every sample. Zavalishin's topology-preserving
//! transform (*The Art of VA Filter Design*), its two integrators trapezoidal and no delay in the
//! loop, in the form `dsp-dynamics`' de-esser had to itself, which runs on this one now.
//!
//! ```
//! use dsp_svf::{Coef, Svf};
//!
//! let (rate, cutoff, q) = (96_000.0, 1_000.0, 2.0);
//! let coef = Coef::new(libm::tan(std::f64::consts::PI * cutoff / rate), 1.0 / q);
//! let mut svf = Svf::new();
//! let out = svf.run(&coef, 1.0);
//! assert!((out.hp + coef.k() * out.bp + out.lp - 1.0).abs() < 1e-12);
//! ```
//!
//! - **It's given `g`,** `tan(π·hz/rate)`, and doesn't work it out, since who calls it does that its
//!   own way: the de-esser by `libm::tan`; a part whose cutoff moves every sample by
//!   `synth_ladder::coef(hz, rate, 0.0)`, which is quicker and holds the cutoff short of half the rate.
//! - **`k` is `1/q`,** the damping, over 0. At the cutoff the low, the band and the high are each `q`
//!   times the input, and the notch is nothing. `k` times the band is 1 at its centre.
//! - **What goes in is what comes out:** `hp + k·bp + lp` is the input, and the notch is `lp + hp`.
//! - **A moving cutoff can't make it run away.** Moving it only hurries or slows the filter's own time,
//!   so with nothing coming in what it holds never grows, however the cutoff moves.
//!
//! **How loud it gets,** at most, for an input that peaks at 1: noise, sines and squares, the cutoff
//! swung from 20 Hz to 20 kHz at 0.7 Hz to 31 kHz, at 96 kHz (measured 2026-12-22):
//!
//! | Q | low | band | high | notch |
//! |---|---|---|---|---|
//! | 0.5 | 1.00 | 0.98 | 2.56 | 2.66 |
//! | 0.707 | 1.21 | 1.15 | 2.41 | 2.41 |
//! | 2 | 2.60 | 2.56 | 3.73 | 2.09 |
//! | 10 | 11.6 | 11.6 | 12.5 | 1.91 |
//! | 50 | 27.5 | 27.5 | 28.0 | 1.54 |
//!
//! So the low and the band stay under `2·q`. The high and the notch let a jump straight through, on top
//! of what they hold, so at a low Q they go over it.
//!
//! [`stage::Filter`] is this as an effect in a chain, one way out at a time.
//!
//! Linear: the ladder's tanh isn't here. Plain arithmetic, the same bits on every machine at any block
//! size; nothing allocates, so it may run on JACK's thread.
//!
//! Written here, not moved.

pub mod stage;
#[cfg(test)]
mod tests;

/// A state below this is set to exactly 0, so a decay never reaches the slow, denormal numbers.
const FLUSH: f64 = 1e-200;

/// The filter's coefficients, for a cutoff and a Q: worked out when either moves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coef {
    k: f64,
    a1: f64,
    a2: f64,
    a3: f64,
}

impl Coef {
    /// For `g`, `tan(π·hz/rate)`, 0 or more, and `k`, `1/q`, over 0.
    #[inline]
    pub fn new(g: f64, k: f64) -> Coef {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        Coef { k, a1, a2, a3: g * a2 }
    }

    /// The damping it was made with, `1/q`.
    #[inline]
    pub fn k(&self) -> f64 {
        self.k
    }

    /// The size of its slowest pole, under 1: what it holds falls by about that at each sample, once
    /// it's left to ring.
    pub fn pole(&self) -> f64 {
        let (g, k) = (self.a2 / self.a1, self.k);
        if k < 2.0 {
            return ((1.0 + g * (g - k)) / (1.0 + g * (g + k))).sqrt();
        }
        // Two apart, at `−(k ± √(k² − 4))/2` times the cutoff, each carried over by the trapezium.
        let apart = (k * k - 4.0).sqrt();
        let size = |s: f64| ((1.0 - g * s) / (1.0 + g * s)).abs();
        size(0.5 * (k - apart)).max(size(0.5 * (k + apart)))
    }
}

/// One sample out, each way at once.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Out {
    /// The low-pass, 12 dB an octave.
    pub lp: f64,
    /// The band-pass, 6 dB an octave either side, `q` at its centre.
    pub bp: f64,
    /// The high-pass, 12 dB an octave.
    pub hp: f64,
    /// All but the cutoff.
    pub notch: f64,
}

/// The filter's memory, one channel's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Svf {
    /// The two integrators: the band's and the low's.
    s: [f64; 2],
}

impl Svf {
    /// Holding nothing.
    pub fn new() -> Svf {
        Svf::default()
    }

    /// Holding nothing again.
    pub fn reset(&mut self) {
        self.s = [0.0; 2];
    }

    /// One sample through.
    #[inline]
    pub fn run(&mut self, coef: &Coef, x: f64) -> Out {
        let s = &mut self.s;
        let v3 = x - s[1];
        let bp = coef.a1 * s[0] + coef.a2 * v3;
        let lp = s[1] + coef.a2 * s[0] + coef.a3 * v3;
        s[0] = 2.0 * bp - s[0];
        s[1] = 2.0 * lp - s[1];
        for v in s.iter_mut() {
            if v.abs() < FLUSH {
                *v = 0.0;
            }
        }
        let notch = x - coef.k * bp;
        Out { lp, bp, hp: notch - lp, notch }
    }
}
