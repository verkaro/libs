//! The family's one deconvolution: what came back, divided in the frequency domain by what was
//! played, held up a little where that's weak, within the sweep's band.
//!
//! What comes out is in time, and circular: time zero (what was played, arriving at once) is at
//! sample 0, later times follow it, and earlier ones are wrapped round to the end. With a sweep,
//! the distortion's harmonics come out early, harmonic `m` by `L·ln m` ([`crate::Sweep::l`]),
//! so they're at the end, clear of the response.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

use crate::sweep::{F1, Sweep, rise};

/// How far the division is held up: this much of the strongest bin's energy added to every
/// bin's, so none divides by nothing. Inside the band the sweep is never more than about 30 dB
/// under its strongest, so this takes nothing off what comes out (under a millionth of a dB at
/// 16 kHz). At `1e-5`, as it first was, the top read 0.08 dB low and the IRs were −44 to
/// −48 dB from their rooms, none closer.
const HELD: f64 = 1e-10;

/// The band the deconvolution is made over, at `f` Hz for a recording at `rate`: 0 below the
/// sweep's start, rising over a third of an octave, falling to its top (20 kHz, or 0.45 of the
/// rate), 0 above.
pub fn band(f: f64, rate: f64) -> f64 {
    let hi = Sweep::top_for(rate);
    rise(f - F1, 0.26 * F1) * rise(hi - f, hi - hi / 1.1)
}

/// What was played, made ready to divide by, over an FFT of `n` points.
pub struct Inverse {
    n: usize,
    spec: Vec<Complex<f64>>,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
}

impl Inverse {
    /// The inverse of `played`, recorded at `rate`: its spectrum's conjugate over its energy,
    /// held up where it's weak, within [`band`]. `n` is at least `played`'s length, and long
    /// enough that what's wanted of the result doesn't wrap onto itself. The reference is
    /// whatever was heard: a sweep at a clock a little off, or starting between two samples, is
    /// made as it was and handed in here, so no recording is ever resampled.
    pub fn new(played: &[f64], n: usize, rate: f64, planner: &mut RealFftPlanner<f64>) -> Inverse {
        Inverse::held(played, n, rate, HELD, planner)
    }

    /// The same, held up by `held` of the strongest bin's energy: more than a sweep wants, for
    /// dividing by something as uneven as one room response, where the weakest of it is mostly noise
    /// (moldymike's room track, 2026-12-21).
    pub fn held(
        played: &[f64],
        n: usize,
        rate: f64,
        held: f64,
        planner: &mut RealFftPlanner<f64>,
    ) -> Inverse {
        assert!(played.len() <= n, "{} samples into an FFT of {n}", played.len());
        let (fwd, inv) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
        let mut t = vec![0.0; n];
        t[..played.len()].copy_from_slice(played);
        let mut spec = fwd.make_output_vec();
        fwd.process(&mut t, &mut spec).expect("fft sizes");
        let bins = spec.len();
        let hz = |k: usize| k as f64 * rate / n as f64;
        let most =
            (0..bins).filter(|k| band(hz(*k), rate) > 0.0).map(|k| spec[k].norm_sqr()).fold(0.0, f64::max);
        let eps = most * held;
        let spec =
            (0..bins).map(|k| spec[k].conj() * band(hz(k), rate) / (spec[k].norm_sqr() + eps)).collect();
        Inverse { n, spec, fwd, inv }
    }

    /// `recorded` (at most `n` samples, silence after) deconvolved: `n` samples, circular.
    pub fn run(&self, recorded: &[f64]) -> Vec<f64> {
        assert!(recorded.len() <= self.n, "{} samples into an FFT of {}", recorded.len(), self.n);
        let mut t = vec![0.0; self.n];
        t[..recorded.len()].copy_from_slice(recorded);
        let mut spec = self.fwd.make_output_vec();
        self.fwd.process(&mut t, &mut spec).expect("fft sizes");
        for (s, k) in spec.iter_mut().zip(&self.spec) {
            *s *= k / self.n as f64;
        }
        self.back(spec, t)
    }

    /// The inverse in time, `n` samples, circular, unscaled by `n`: what a recording is
    /// convolved with, for matching.
    pub(crate) fn kernel(&self) -> Vec<f64> {
        self.back(self.spec.clone(), vec![0.0; self.n])
    }

    /// A spectrum back in time. The two bins that are real in a real signal's are made so.
    fn back(&self, mut spec: Vec<Complex<f64>>, mut t: Vec<f64>) -> Vec<f64> {
        spec[0].im = 0.0;
        if self.n.is_multiple_of(2)
            && let Some(last) = spec.last_mut()
        {
            last.im = 0.0;
        }
        self.inv.process(&mut spec, &mut t).expect("fft sizes");
        t
    }
}
