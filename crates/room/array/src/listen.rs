//! Several mics as spectra in step, and what they have in common.

use crate::Complex;
use dsp_stft::{Forward, Stft};
use std::ops::Range;

/// Several mics' sound going in, the same frames of each coming out together.
///
/// Only whole frames are given: those at the very start, with the silence before the sound in them,
/// would count as quieter than the room is. They keep the numbers [`Stft::start`] gives them, so the
/// first is `frame/hop − 1`, rounded up.
pub struct Listen {
    stft: Stft,
    mics: Vec<Forward>,
    /// Frames made, whole or not.
    t: usize,
}

impl Listen {
    pub fn new(stft: &Stft, mics: usize) -> Listen {
        Listen { stft: stft.clone(), mics: (0..mics).map(|_| stft.forward()).collect(), t: 0 }
    }

    /// More of every mic, all as long: `each` is given every frame this completes, its number and its
    /// spectra, `[mic][bin]`.
    pub fn push<X: AsRef<[f64]>>(&mut self, x: &[X], mut each: impl FnMut(usize, &[Vec<Complex<f64>>])) {
        assert_eq!(x.len(), self.mics.len(), "as many sounds as mics");
        let n = x.first().map_or(0, |x| x.as_ref().len());
        // A frame's worth at a time, so a whole take's spectra are never held at once.
        for from in (0..n).step_by(self.stft.frame()) {
            let to = n.min(from + self.stft.frame());
            let mut made: Vec<Vec<Vec<Complex<f64>>>> = vec![];
            for (j, (mic, x)) in self.mics.iter_mut().zip(x).enumerate() {
                let x = x.as_ref();
                assert_eq!(x.len(), n, "mic {j} is as long as the first");
                let mut i = 0;
                mic.push(&x[from..to], |s| {
                    if i == made.len() {
                        made.push(vec![]);
                    }
                    made[i].push(s.to_vec());
                    i += 1;
                });
            }
            for frame in made {
                if self.stft.start(self.t) >= 0 {
                    each(self.t, &frame);
                }
                self.t += 1;
            }
        }
    }
}

/// What several mics have in common, bin by bin: the mean of `xᵢ·x̄ⱼ` over the frames it's been given.
#[derive(Clone)]
pub struct Covariance {
    mics: usize,
    bins: Range<usize>,
    /// What's kept of the past at each frame: 1 for all of it.
    keep: f64,
    /// By bin, the lower half row by row.
    sums: Vec<Complex<f64>>,
    /// The frames' weights, summed, and their squares.
    weight: f64,
    squares: f64,
}

impl Covariance {
    /// Over everything it's given, every frame alike. Only `bins` are kept.
    pub fn span(mics: usize, bins: Range<usize>) -> Covariance {
        let n = bins.len() * mics * (mics + 1) / 2;
        let sums = vec![Complex::new(0.0, 0.0); n];
        Covariance { mics, bins, keep: 1.0, sums, weight: 0.0, squares: 0.0 }
    }

    /// Forgetting as it goes: a frame counts for `1/e` once `frames` more have come. It settles to as
    /// much as a span of about twice that many ([`Covariance::frames`]).
    pub fn forgetting(mics: usize, bins: Range<usize>, frames: f64) -> Covariance {
        assert!(frames > 0.0);
        Covariance { keep: libm::exp(-1.0 / frames), ..Covariance::span(mics, bins) }
    }

    pub fn mics(&self) -> usize {
        self.mics
    }

    pub fn bins(&self) -> Range<usize> {
        self.bins.clone()
    }

    /// One frame more: every mic's whole spectrum.
    pub fn add<X: AsRef<[Complex<f64>]>>(&mut self, frame: &[X]) {
        assert_eq!(frame.len(), self.mics, "as many spectra as mics");
        let n = self.mics * (self.mics + 1) / 2;
        for (k, sums) in self.bins.clone().zip(self.sums.chunks_mut(n.max(1))) {
            let mut sums = sums.iter_mut();
            for i in 0..self.mics {
                let x = frame[i].as_ref()[k];
                for y in &frame[..=i] {
                    let s = sums.next().expect("a half of a square");
                    *s = *s * self.keep + x * y.as_ref()[k].conj();
                }
            }
        }
        self.weight = self.weight * self.keep + 1.0;
        self.squares = self.squares * self.keep * self.keep + 1.0;
    }

    /// Everything forgotten: a door, a car, and it begins again.
    pub fn clear(&mut self) {
        self.sums.fill(Complex::new(0.0, 0.0));
        (self.weight, self.squares) = (0.0, 0.0);
    }

    /// How many frames, all alike, would say as much: how far it can be trusted. Frames that overlap
    /// tell less than this each, and a reach worked out from few reads too high, by about
    /// `10·log₁₀(N / (N − mics + 1))` for `N` that don't.
    pub fn frames(&self) -> f64 {
        if self.squares > 0.0 { self.weight * self.weight / self.squares } else { 0.0 }
    }

    /// Bin `k`'s, row by row. Zeros before the first frame.
    pub fn at(&self, k: usize) -> Vec<Complex<f64>> {
        assert!(self.bins.contains(&k), "bin {k} of {:?}", self.bins);
        let m = self.mics;
        let n = m * (m + 1) / 2;
        let half = &self.sums[(k - self.bins.start) * n..][..n];
        let g = if self.weight > 0.0 { 1.0 / self.weight } else { 0.0 };
        let mut r = vec![Complex::new(0.0, 0.0); m * m];
        for i in 0..m {
            for j in 0..=i {
                let v = half[i * (i + 1) / 2 + j] * g;
                r[j * m + i] = v.conj();
                r[i * m + j] = v;
            }
        }
        r
    }
}
