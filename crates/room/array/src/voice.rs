//! How the voice reaches each mic, against the anchor: what a filter holds still while it takes the
//! noise out. From two places, each good where the other isn't:
//!
//! - **The phrases** ([`spoken`]): the voice as it was, its mouth where it was, wherever it stands over
//!   the noise.
//! - **The room print** ([`Print`]): sweeps from a speaker near the mouth's place, good where a voice
//!   has nothing, as a high one hasn't in the bass.

use crate::reach::LEAST;
use crate::{Complex, db, matrix};
use dsp_stft::Stft;
use realfft::RealFftPlanner;
use std::ops::Range;

/// Where the print is trusted alone, and the phrases alone, by how far the voice stands over the noise
/// at the anchor, dB. Between, some of each.
pub const PRINT_UNDER: f64 = 10.0;
pub const PHRASES_OVER: f64 = 20.0;

/// When somebody's talking, in samples from the take's beginning: in order, none touching the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Phrases(Vec<Range<usize>>);

impl Phrases {
    /// Any ranges: put in order, and joined where they meet. Empty ones are dropped.
    pub fn new(mut at: Vec<Range<usize>>) -> Phrases {
        at.retain(|r| r.start < r.end);
        at.sort_by_key(|r| r.start);
        let mut out: Vec<Range<usize>> = vec![];
        for r in at {
            match out.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => out.push(r),
            }
        }
        Phrases(out)
    }

    pub fn ranges(&self) -> &[Range<usize>] {
        &self.0
    }

    /// Those that end after `from`.
    fn after(&self, from: isize) -> &[Range<usize>] {
        &self.0[self.0.partition_point(|r| r.end as isize <= from)..]
    }

    /// Whether more than half of `frame` samples from `start` is somebody talking.
    pub fn speaking(&self, start: isize, frame: usize) -> bool {
        let end = start + frame as isize;
        let said: isize = self
            .after(start)
            .iter()
            .take_while(|r| (r.start as isize) < end)
            .map(|r| (r.end as isize).min(end) - (r.start as isize).max(start))
            .sum();
        2 * said > frame as isize
    }

    /// Whether `frame` samples from `start` are all in a pause, and `wait` or more after the phrase
    /// before, for the room to have rung out.
    pub fn resting(&self, start: isize, frame: usize, wait: usize) -> bool {
        let next = self.after(start - wait as isize).first();
        next.is_none_or(|r| r.start as isize >= start + frame as isize)
    }
}

/// How the voice reaches each mic, from the noise's covariance and that of the phrases, noise and all:
/// the direction that stands furthest out of the noise (the main eigenvector, the noise whitened). The
/// anchor's is 1, and a mic silent in either gets 0.
///
/// With it, how far the voice stands over the noise at the anchor, dB. It's the one thing that says
/// whether to believe the rest: with nobody talking there's always some direction that stands out. None
/// if the anchor is silent in either, or has nothing of what stands out.
pub fn spoken(noise: &[Complex<f64>], phrases: &[Complex<f64>]) -> Option<(Vec<Complex<f64>>, f64)> {
    let n = noise.len().isqrt();
    assert_eq!(noise.len(), phrases.len(), "the same mics");
    let finite = |r: &[Complex<f64>]| r.iter().all(|v| v.re.is_finite() && v.im.is_finite());
    let on = |j: usize| noise[j * n + j].re > 0.0 && phrases[j * n + j].re > 0.0;
    if n == 0 || !finite(noise) || !finite(phrases) || !on(0) {
        return None;
    }
    let over = db((phrases[0].re / noise[0].re - 1.0).max(1e-6));
    let mics: Vec<usize> = (0..n).filter(|j| on(*j)).collect();
    let m = mics.len();
    // Each mic in units of its own noise.
    let size: Vec<f64> = mics.iter().map(|j| noise[j * n + j].re.sqrt()).collect();
    let level = |r: &[Complex<f64>]| -> Vec<Complex<f64>> {
        (0..m * m).map(|k| r[mics[k / m] * n + mics[k % m]] / (size[k / m] * size[k % m])).collect()
    };
    let white = matrix::Cholesky::new(&level(noise), LEAST)?;
    // L⁻¹·R·L⁻ᴴ, a side at a time: R's rows, conjugated, are its columns.
    let side = |r: &[Complex<f64>]| -> Vec<Complex<f64>> {
        let rows: Vec<Vec<Complex<f64>>> = (0..m)
            .map(|i| white.whiten(&r[i * m..i * m + m].iter().map(|v| v.conj()).collect::<Vec<_>>()))
            .collect();
        (0..m * m).map(|k| rows[k % m][k / m]).collect()
    };
    let (_, main) = matrix::eigen(&side(&side(&level(phrases)))).into_iter().next()?;
    let d = white.colour(&main);
    let all: f64 = d.iter().map(|d| d.norm_sqr()).sum();
    if d[0].norm_sqr() <= 1e-12 * all {
        return None;
    }
    let mut out = vec![Complex::new(0.0, 0.0); n];
    for ((j, d1), s) in mics.iter().zip(&d).zip(&size) {
        out[*j] = d1 / d[0] * (s / size[0]);
    }
    Some((out, over))
}

/// The room's response at every mic to a speaker near the mouth's place, as a voice.
#[derive(Clone, Debug)]
pub struct Print {
    bins: Range<usize>,
    /// By bin: None where the anchor has nothing.
    at: Vec<Option<Vec<Complex<f64>>>>,
}

impl Print {
    /// `responses`, a mic each, from sweeps played at once to all of them: their gaps kept, since it's
    /// when each begins against the others that counts. For a filter settled on `stft`'s spectra.
    pub fn new<X: AsRef<[f64]>>(responses: &[X], stft: &Stft, rate: f64, bins: Range<usize>) -> Print {
        let mics = responses.len();
        let long = responses.iter().map(|x| x.as_ref().len()).max().unwrap_or(0);
        // Finer than the filter's bins, so each is settled on the responses all about it.
        let n = long.max(8 * stft.frame()).next_power_of_two();
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let spectra: Vec<Vec<Complex<f64>>> = responses
            .iter()
            .map(|x| {
                let mut t = x.as_ref().to_vec();
                t.resize(n, 0.0);
                let mut f = fft.make_output_vec();
                fft.process(&mut t, &mut f).expect("sizes from the plan");
                f
            })
            .collect();
        let (step, wide) = (rate / n as f64, stft.hz(1, rate));
        let one = |k: usize| -> Option<Vec<Complex<f64>>> {
            let hz = stft.hz(k, rate);
            let lo = (((hz - wide) / step).floor().max(0.0) as usize) + 1;
            let hi = (((hz + wide) / step).ceil() as usize).min(n / 2 + 1);
            let mut r = vec![Complex::new(0.0, 0.0); mics * mics];
            for i in lo..hi {
                for a in 0..mics {
                    for b in 0..mics {
                        r[a * mics + b] += spectra[a][i] * spectra[b][i].conj();
                    }
                }
            }
            let sound = r.iter().all(|v| v.re.is_finite() && v.im.is_finite());
            if !sound || r.first().is_none_or(|v| v.re <= 0.0) {
                return None;
            }
            let (_, d) = matrix::eigen(&r).into_iter().next()?;
            (d[0].norm_sqr() > 1e-12).then(|| d.iter().map(|v| v / d[0]).collect())
        };
        Print { at: bins.clone().map(one).collect(), bins }
    }

    /// How a voice at the speaker's place reaches each mic in bin `k`, the anchor's being 1. None if the
    /// anchor has nothing there, or the bin wasn't asked for.
    pub fn at(&self, k: usize) -> Option<&[Complex<f64>]> {
        let k = k.checked_sub(self.bins.start)?;
        self.at.get(k)?.as_deref()
    }
}

/// How much to believe the phrases, 0 to 1, with a voice `over` dB over the noise and a print to fall
/// back on.
pub fn belief(over: f64) -> f64 {
    ((over - PRINT_UNDER) / (PHRASES_OVER - PRINT_UNDER)).clamp(0.0, 1.0)
}
