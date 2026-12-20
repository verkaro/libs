//! A sound as short spectra, one after another, and back: the short-time Fourier transform and its
//! inverse by weighted overlap-add. Written for moldymike, 2026-12-19 (its `BRIEF-moldymike.md`,
//! step 2), from the textbook form.
//!
//! - **Exact.** Spectra left alone come back as the sound they were made from, its first and last
//!   frames too, to `f64`'s rounding.
//! - **Any frame and hop,** the hop up to half the frame, whether or not it divides it. A [`Stft`] is
//!   one size, and as many as are wanted can run at once.
//! - **A piece at a time,** pieces of any size giving the same bits. [`Forward`] hands over each
//!   spectrum once its frame is in, [`Inverse`] each hop of sound once nothing more will be added to
//!   it. The bits are the same for one build on one machine: `realfft` picks its code as it runs.
//!
//! **Where a frame lies.** Frame `t` begins `t·hop − lead` samples into the sound, `lead` being
//! `frame − hop` ([`Stft::start`]). So the first frame ends with the sound's first hop, every sample
//! is in as many frames as any other, and what's before the sound and after it is zeros.
//!
//! **The windows.** In goes a Hann window; coming back, that window over the sum of its own square
//! laid out every hop, which is what makes it exact. So a spectrum changed on the way fades in and
//! out with its frame. A filter applied here is circular, though: one longer than the frame wraps
//! round, and it's for whoever applies it to make it fit.
//!
//! **Levels.** A spectrum isn't scaled: a sine of amplitude `a` on a bin reads `a·frame/4`, and noise
//! of variance `v` has a mean square of `v·`[`Stft::energy`] in every bin but the ends.

use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

pub use realfft::num_complex::Complex;

#[cfg(test)]
mod tests;

/// One size of frame and hop: its transforms and windows. Cheap to clone.
#[derive(Clone)]
pub struct Stft {
    hop: usize,
    /// Into the spectrum, and back out of it (its scale with it). A frame long.
    window: Arc<[f64]>,
    back: Arc<[f64]>,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
}

impl Stft {
    /// Frames of `frame` samples every `hop`, which is at least 1 and at most half of `frame`: any
    /// further apart and there'd be samples no window lets through.
    pub fn new(frame: usize, hop: usize) -> Stft {
        assert!(hop >= 1 && 2 * hop <= frame, "a hop of {hop} for a frame of {frame}");
        let window: Arc<[f64]> = (0..frame)
            .map(|k| 0.5 - 0.5 * libm::cos(std::f64::consts::TAU * k as f64 / frame as f64))
            .collect();
        // The window's square, laid out every hop, repeats every hop.
        let mut sum = vec![0.0; hop];
        for (k, w) in window.iter().enumerate() {
            sum[k % hop] += w * w;
        }
        let back = window.iter().enumerate().map(|(k, w)| w / (sum[k % hop] * frame as f64)).collect();
        let mut p = RealFftPlanner::<f64>::new();
        Stft { hop, window, back, fwd: p.plan_fft_forward(frame), inv: p.plan_fft_inverse(frame) }
    }

    /// The same in seconds at `rate`, each to the nearest sample.
    pub fn seconds(frame: f64, hop: f64, rate: f64) -> Stft {
        Stft::new((frame * rate).round() as usize, (hop * rate).round() as usize)
    }

    pub fn frame(&self) -> usize {
        self.window.len()
    }

    pub fn hop(&self) -> usize {
        self.hop
    }

    /// How many bins a spectrum has, 0 Hz to half the rate.
    pub fn bins(&self) -> usize {
        self.frame() / 2 + 1
    }

    /// Bin `k`'s frequency at `rate`.
    pub fn hz(&self, k: usize, rate: f64) -> f64 {
        k as f64 * rate / self.frame() as f64
    }

    /// The window's energy: the sum of its square.
    pub fn energy(&self) -> f64 {
        self.window.iter().map(|w| w * w).sum()
    }

    /// How far before the sound the first frame begins.
    pub fn lead(&self) -> usize {
        self.frame() - self.hop
    }

    /// The sample frame `t` begins at.
    pub fn start(&self, t: usize) -> isize {
        (t * self.hop) as isize - self.lead() as isize
    }

    /// How many frames a sound of `n` samples makes: every one with some of it in.
    pub fn frames(&self, n: usize) -> usize {
        if n == 0 { 0 } else { (n + self.lead()).div_ceil(self.hop) }
    }

    /// Into spectra, a piece at a time.
    pub fn forward(&self) -> Forward {
        Forward {
            held: vec![0.0; self.lead()],
            n: 0,
            made: 0,
            time: vec![0.0; self.frame()],
            freq: self.fwd.make_output_vec(),
            scratch: self.fwd.make_scratch_vec(),
            stft: self.clone(),
        }
    }

    /// Back from them, a spectrum at a time.
    pub fn inverse(&self) -> Inverse {
        Inverse {
            sum: vec![0.0; self.frame()],
            skip: self.lead(),
            time: vec![0.0; self.frame()],
            freq: self.inv.make_input_vec(),
            scratch: self.inv.make_scratch_vec(),
            stft: self.clone(),
        }
    }

    /// The whole of `x` as spectra.
    pub fn spectra(&self, x: &[f64]) -> Vec<Vec<Complex<f64>>> {
        let mut out = Vec::with_capacity(self.frames(x.len()));
        let mut f = self.forward();
        f.push(x, |s| out.push(s.to_vec()));
        f.finish(|s| out.push(s.to_vec()));
        out
    }

    /// `n` samples back from their spectra.
    pub fn sound(&self, spectra: &[Vec<Complex<f64>>], n: usize) -> Vec<f64> {
        let mut out = Vec::with_capacity(n + self.hop);
        let mut inv = self.inverse();
        spectra.iter().for_each(|s| inv.push(s, &mut out));
        out.resize(n, 0.0);
        out
    }
}

/// A sound going in. It allocates nothing once its first piece has been through.
pub struct Forward {
    stft: Stft,
    /// What the next frame has so far.
    held: Vec<f64>,
    /// Samples in, and frames made of them.
    n: usize,
    made: usize,
    time: Vec<f64>,
    freq: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
}

impl Forward {
    /// More of the sound: `each` is given every spectrum this completes, in order.
    pub fn push(&mut self, x: &[f64], mut each: impl FnMut(&[Complex<f64>])) {
        self.n += x.len();
        self.take(x, &mut each);
    }

    /// The sound is over: the spectra of the frames still holding some of it, zeros after it.
    pub fn finish(mut self, mut each: impl FnMut(&[Complex<f64>])) {
        let left = self.stft.frames(self.n) - self.made;
        if left > 0 {
            let zeros = vec![0.0; self.stft.frame() + (left - 1) * self.stft.hop - self.held.len()];
            self.take(&zeros, &mut each);
        }
    }

    fn take(&mut self, mut x: &[f64], each: &mut impl FnMut(&[Complex<f64>])) {
        let frame = self.stft.frame();
        while !x.is_empty() {
            let (now, rest) = x.split_at(x.len().min(frame - self.held.len()));
            self.held.extend_from_slice(now);
            x = rest;
            if self.held.len() == frame {
                for ((t, v), w) in self.time.iter_mut().zip(&self.held).zip(&*self.stft.window) {
                    *t = v * w;
                }
                let fwd = &self.stft.fwd;
                fwd.process_with_scratch(&mut self.time, &mut self.freq, &mut self.scratch)
                    .expect("sizes from the plan");
                each(&self.freq);
                self.made += 1;
                self.held.drain(..self.stft.hop);
            }
        }
    }
}

/// A sound coming back.
pub struct Inverse {
    stft: Stft,
    /// From where the next spectrum's frame begins, what's been added so far.
    sum: Vec<f64>,
    /// What's still to come of the time before the sound.
    skip: usize,
    time: Vec<f64>,
    freq: Vec<Complex<f64>>,
    scratch: Vec<Complex<f64>>,
}

impl Inverse {
    /// The next spectrum. What it finishes goes on the end of `out`: a hop, but for the first few,
    /// which finish what's before the sound. After the last, `out` runs on past the sound by less than
    /// a hop, for the caller to cut.
    pub fn push(&mut self, spectrum: &[Complex<f64>], out: &mut Vec<f64>) {
        self.freq.copy_from_slice(spectrum);
        // A real sound has nothing imaginary at 0 Hz, nor at half the rate if there's a bin there.
        self.freq[0].im = 0.0;
        if self.stft.frame().is_multiple_of(2) {
            self.freq[self.stft.frame() / 2].im = 0.0;
        }
        let inv = &self.stft.inv;
        inv.process_with_scratch(&mut self.freq, &mut self.time, &mut self.scratch)
            .expect("sizes from the plan");
        for ((y, t), w) in self.sum.iter_mut().zip(&self.time).zip(&*self.stft.back) {
            *y += t * w;
        }
        let hop = self.stft.hop;
        let skip = self.skip.min(hop);
        self.skip -= skip;
        out.extend_from_slice(&self.sum[skip..hop]);
        self.sum.copy_within(hop.., 0);
        let left = self.sum.len() - hop;
        self.sum[left..].fill(0.0);
    }
}
