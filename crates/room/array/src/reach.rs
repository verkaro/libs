//! What could be cancelled from the anchor, from the covariance of the noise.
//!
//! - The **ceiling** is the most the other mics could take out with no voice to protect.
//! - The **reach** is the most with the voice's direct sound left exactly as the anchor has it (an
//!   MVDR filter), and its stray under a limit.
//! - **Stray** is what comes out if every mic holds noise as loud as its own room tone but unrelated
//!   from mic to mic, against the anchor's: what the filter does to noise it never learned. It's
//!   measured against each mic's own level, so a gain knob can't move it, nor can a mic's place in
//!   time.

use crate::{Complex, db, matrix::Cholesky};

/// The least loading there ever is, against each mic's own level. It's what a mic with hiss 50 dB
/// under its room tone has of its own anyway, and keeps a solve from dividing by nothing.
pub const LEAST: f64 = 1e-5;

/// A filter settled at one frequency, and what it does to the noise it was settled on.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled {
    /// What comes out is `Σ w̄ⱼ·xⱼ`. Nothing for a mic that gave nothing.
    pub weights: Vec<Complex<f64>>,
    /// The noise's power at the anchor, and what's left of it.
    pub before: f64,
    pub after: f64,
    /// dB.
    pub stray: f64,
    /// How much was added to each mic's own level to keep stray under its limit: [`LEAST`] if nothing
    /// had to be.
    pub load: f64,
}

impl Settled {
    /// dB taken off the noise.
    pub fn reach(&self) -> f64 {
        db(self.before / self.after)
    }
}

/// What comes out of `weights`, `Σ w̄ⱼ·xⱼ`, where the covariance is `r`.
pub(crate) fn power(r: &[Complex<f64>], weights: &[Complex<f64>]) -> f64 {
    let n = weights.len();
    let row = |(i, w): (usize, &Complex<f64>)| {
        let x: Complex<f64> = r[i * n..i * n + n].iter().zip(weights).map(|(r, w)| r * w).sum();
        (w.conj() * x).re
    };
    weights.iter().enumerate().map(row).sum()
}

/// The reach over a band: what's taken off the power of all of it, dB.
pub fn over<'a>(band: impl IntoIterator<Item = &'a Settled>) -> f64 {
    let (a, b) = band.into_iter().fold((0.0, 0.0), |(a, b), s| (a + s.before, b + s.after));
    db(a / b)
}

/// How alike mics `i` and `j` are in covariance `r`, 0 to 1, with the phase between them. 0 if either
/// is silent.
pub fn coherence(r: &[Complex<f64>], i: usize, j: usize) -> Complex<f64> {
    let n = r.len().isqrt();
    let p = r[i * n + i].re * r[j * n + j].re;
    if p > 0.0 { r[i * n + j] / p.sqrt() } else { Complex::new(0.0, 0.0) }
}

/// A covariance with every mic's own level made 1, and which mics those are: one that gave nothing is
/// left out. None if the anchor did, or there's a number that isn't one.
struct Level {
    mics: Vec<usize>,
    /// Each one's level, not squared.
    size: Vec<f64>,
    r: Vec<Complex<f64>>,
}

fn level(r: &[Complex<f64>], without: Option<usize>) -> Option<Level> {
    let n = r.len().isqrt();
    assert_eq!(n * n, r.len(), "a covariance is square");
    if r.iter().any(|v| !(v.re.is_finite() && v.im.is_finite())) || n == 0 || r[0].re <= 0.0 {
        return None;
    }
    let mics: Vec<usize> = (0..n).filter(|j| r[j * n + j].re > 0.0 && Some(*j) != without).collect();
    let size: Vec<f64> = mics.iter().map(|j| r[j * n + j].re.sqrt()).collect();
    let mut out = Vec::with_capacity(mics.len() * mics.len());
    for (i, a) in mics.iter().zip(&size) {
        out.extend(mics.iter().zip(&size).map(|(j, b)| r[i * n + j] / (a * b)));
    }
    Some(Level { mics, size, r: out })
}

/// The ceiling, dB, with no limit on stray. None if the anchor is silent.
pub fn ceiling(r: &[Complex<f64>]) -> Option<f64> {
    let l = level(r, None)?;
    let mut one = vec![Complex::new(0.0, 0.0); l.mics.len()];
    one[0].re = 1.0;
    Some(db(Cholesky::new(&l.r, LEAST)?.solve(&one)[0].re))
}

/// How much of the anchor's noise the others account for between them, 0 to 1: the ceiling, said
/// another way.
pub fn multiple_coherence(r: &[Complex<f64>]) -> Option<f64> {
    ceiling(r).map(|db| (1.0 - libm::pow(10.0, -db / 10.0)).max(0.0))
}

/// The filter that leaves `voice` as the anchor has it and takes out the most of noise whose covariance
/// is `r`, with the least loading that keeps its stray under `limit` dB (0 or more; None for no limit).
/// None if the anchor is silent or doesn't have the voice.
pub fn settle(r: &[Complex<f64>], voice: &[Complex<f64>], limit: Option<f64>) -> Option<Settled> {
    settle_without(r, voice, limit, None)
}

fn settle_without(
    r: &[Complex<f64>],
    voice: &[Complex<f64>],
    limit: Option<f64>,
    without: Option<usize>,
) -> Option<Settled> {
    let n = r.len().isqrt();
    assert_eq!(voice.len(), n, "a voice at every mic");
    let l = level(r, without)?;
    let anchor = voice[0];
    if anchor.norm_sqr() <= 0.0 || voice.iter().any(|v| !(v.re.is_finite() && v.im.is_finite())) {
        return None;
    }
    // The voice against the anchor's, in units of each mic's own level. Stray is then the weights'
    // squares, summed.
    let d: Vec<Complex<f64>> =
        l.mics.iter().zip(&l.size).map(|(j, s)| voice[*j] / anchor * (l.size[0] / s)).collect();
    let at = |load: f64| -> Option<(Vec<Complex<f64>>, f64)> {
        let v = Cholesky::new(&l.r, load)?.solve(&d);
        let g: f64 = d.iter().zip(&v).map(|(d, v)| (d.conj() * v).re).sum();
        let w: Vec<_> = v.iter().map(|v| v / g).collect();
        let stray = db(w.iter().map(|w| w.norm_sqr()).sum());
        Some((w, stray))
    };
    let (mut load, mut best) = (LEAST, at(LEAST)?);
    if let Some(limit) = limit.map(|l| l.max(0.0))
        && best.1 > limit
    {
        // More loading never makes more stray, and enough of it makes none: halved in on, in dB.
        let (mut lo, mut hi) = (LEAST, 1e9);
        for _ in 0..60 {
            let mid = (lo * hi).sqrt();
            let now = at(mid)?;
            if now.1 > limit {
                lo = mid;
            } else {
                (hi, load, best) = (mid, mid, now);
            }
        }
    }
    let (w, stray) = best;
    let after = power(&l.r, &w);
    let before = r[0].re;
    let mut weights = vec![Complex::new(0.0, 0.0); n];
    for ((j, size), w) in l.mics.iter().zip(&l.size).zip(&w) {
        weights[*j] = w * (l.size[0] / size);
    }
    Some(Settled { weights, before, after: after * before, stray, load })
}

/// [`settle`] with mic `j` left out, as if it weren't there.
pub fn without(r: &[Complex<f64>], voice: &[Complex<f64>], limit: Option<f64>, j: usize) -> Option<Settled> {
    assert!(j > 0, "the anchor can't be left out");
    settle_without(r, voice, limit, Some(j))
}

/// What each mic but the anchor is worth over a band: the dB of reach that go if it's left out, worked
/// out from the same noise. The band is a covariance for every bin of it, and a voice. None if there's no
/// band, or the anchor is silent anywhere in it.
pub fn worth(
    noise: &[Vec<Complex<f64>>],
    voice: &[Vec<Complex<f64>>],
    limit: Option<f64>,
) -> Option<Vec<f64>> {
    assert_eq!(noise.len(), voice.len(), "a voice for every bin");
    let mics = voice.first()?.len();
    let reach = |j: Option<usize>| -> Option<f64> {
        let all: Option<Vec<Settled>> =
            noise.iter().zip(voice).map(|(r, d)| settle_without(r, d, limit, j)).collect();
        Some(over(&all?))
    };
    let all = reach(None)?;
    (1..mics).map(|j| Some(all - reach(Some(j))?)).collect()
}
