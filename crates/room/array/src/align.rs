//! Each mic against the anchor, from somebody talking: how much later it hears them, which way up it is,
//! and how loud. By the cross-spectrum's phase alone (GCC-PHAT), each bin counted for as much as the two
//! mics agree there, so one that holds only noise says little.
//!
//! **Not for a figure-8 with its null on the mouth.** It has next to no direct sound, so what's found is a
//! reflection metres off, or the little that leaks, either way up, and it can look half sure of itself.
//! Where it stands is the omni's beside it, and its null is [`crate::arrival::Heard::level`]'s to read.

use crate::{Complex, db};
use dsp_stft::Stft;
use realfft::RealFftPlanner;
use std::ops::Range;

/// Where in the spectrum it listens, Hz: over the room's bass, where every mic hears everything at once,
/// and under the top, where a voice has little.
pub const BAND: (f64, f64) = (200.0, 8000.0);

/// The furthest apart two arrivals are looked for, s: 3.4 m.
pub const FURTHEST: f64 = 0.010;

/// How many times finer than a sample the delay's first looked for.
const FINER: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aligned {
    /// Later than the anchor, s.
    pub delay: f64,
    /// Upside down against it.
    pub inverted: bool,
    /// Louder than it, dB.
    pub level: f64,
    /// How much of what the two share is that one delay, 0 to 1. In the hard room a mic up to 0.9 m off
    /// read 0.66 or more. It doesn't say whether anybody spoke: two mics close together share the room's
    /// noise too, and read 0.58 with nobody there. Give it frames with the voice in them.
    pub sure: f64,
}

/// Frames with the voice in them, taken in.
pub struct Align {
    stft: Stft,
    rate: f64,
    bins: Range<usize>,
    /// By mic, by bin: `xⱼ·x̄₀`, and `|xⱼ|²`.
    cross: Vec<Vec<Complex<f64>>>,
    power: Vec<Vec<f64>>,
}

impl Align {
    pub fn new(stft: &Stft, mics: usize, rate: f64) -> Align {
        let step = rate / stft.frame() as f64;
        let bins = (BAND.0 / step).ceil() as usize..((BAND.1 / step) as usize + 1).min(stft.bins() - 1);
        Align {
            stft: stft.clone(),
            rate,
            cross: vec![vec![Complex::new(0.0, 0.0); bins.len()]; mics],
            power: vec![vec![0.0; bins.len()]; mics],
            bins,
        }
    }

    /// A frame more: every mic's whole spectrum.
    pub fn add<X: AsRef<[Complex<f64>]>>(&mut self, frame: &[X]) {
        assert_eq!(frame.len(), self.cross.len(), "as many spectra as mics");
        let anchor = &frame[0].as_ref()[self.bins.clone()];
        for ((x, cross), power) in frame.iter().zip(&mut self.cross).zip(&mut self.power) {
            let x = &x.as_ref()[self.bins.clone()];
            for (((x, a), c), p) in x.iter().zip(anchor).zip(cross).zip(power) {
                *c += x * a.conj();
                *p += x.norm_sqr();
            }
        }
    }

    /// Every mic, the anchor first. None for a mic that gave nothing, or for all of them if the anchor
    /// did.
    pub fn mics(&self) -> Vec<Option<Aligned>> {
        let n = self.stft.frame() * FINER;
        let inverse = RealFftPlanner::<f64>::new().plan_fft_inverse(n);
        let rate = self.rate * FINER as f64;
        let furthest = ((FURTHEST * rate) as usize).min(n / 2 - 1);
        let one = |cross: &[Complex<f64>], power: &[f64]| -> Option<Aligned> {
            let (all, anchor) = (power.iter().sum::<f64>(), self.power[0].iter().sum::<f64>());
            if !(all > 0.0 && anchor > 0.0 && all.is_finite() && anchor.is_finite()) {
                return None;
            }
            let mut f = inverse.make_input_vec();
            let mut weights = 0.0;
            let bins = cross.iter().zip(power).zip(&self.power[0]);
            for (f, ((c, p), a)) in f[self.bins.clone()].iter_mut().zip(bins) {
                let alike = if p * a > 0.0 { c.norm_sqr() / (p * a) } else { 0.0 };
                if alike > 0.0 {
                    *f = c / c.norm() * alike;
                    weights += alike;
                }
            }
            let mut t = inverse.make_output_vec();
            inverse.process(&mut f, &mut t).ok()?;
            // Each way from no delay at all.
            let at = |k: isize| t[k.rem_euclid(n as isize) as usize];
            let far = furthest as isize;
            let k = (-far..=far).max_by(|a, b| at(*a).abs().total_cmp(&at(*b).abs()))?;
            let (off, peak) = summit(at(k - 1).abs(), at(k).abs(), at(k + 1).abs());
            Some(Aligned {
                delay: (k as f64 + off) / rate,
                inverted: at(k) < 0.0,
                level: db(all / anchor),
                // A bin of size 1 makes a cosine of amplitude 2.
                sure: (peak / (2.0 * weights)).min(1.0),
            })
        };
        self.cross.iter().zip(&self.power).map(|(c, p)| one(c, p)).collect()
    }
}

/// Where three points, the middle one the highest, have their summit, against the middle one, and how
/// high: a parabola's.
pub(crate) fn summit(a: f64, b: f64, c: f64) -> (f64, f64) {
    let bend = a - 2.0 * b + c;
    if bend >= 0.0 {
        return (0.0, b);
    }
    let off = (0.5 * (a - c) / bend).clamp(-0.5, 0.5);
    (off, b - 0.25 * (a - c) * off)
}

/// How a mic's delay changes over a take, from `(when, delay)` in seconds: the slope of the line through
/// them, in seconds a second (1e-6 is one part in a million). On one clock it's nothing, and a mouth or a
/// mic that moved is a step. None for fewer than two, or all at one time.
pub fn drift(at: &[(f64, f64)]) -> Option<f64> {
    let n = at.len() as f64;
    let (t, d) = at.iter().fold((0.0, 0.0), |(t, d), x| (t + x.0 / n, d + x.1 / n));
    let (up, along) =
        at.iter().fold((0.0, 0.0), |(u, a), x| (u + (x.0 - t) * (x.1 - d), a + (x.0 - t) * (x.0 - t)));
    (along > 0.0).then_some(up / along)
}
