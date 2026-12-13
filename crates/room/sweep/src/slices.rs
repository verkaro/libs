//! A sweep's spoiled slices left out (Warren, 2026-11-27, `../IrmaSweep.md`, "Several sweeps
//! against a spoiled one"): a click, a door, a car, found where it's short and left out of the
//! average only there.
//!
//! Each sweep's IR is put back through the same sweep, which gives each sweep's recording again,
//! all lined up on one clock. A click, smeared along the IR by the deconvolution, is short again
//! there. Those are compared in slices of time and frequency. Where one sweep is far from the
//! others' middle, against how far they usually are thereabouts, its slice is left out.
//!
//! What's handed back is a correction to the plain average, made only from the slices left out.
//! **Where nothing is left out there's no correction at all,** and the IR is the average to the
//! bit. Nothing is made up: a slice every sweep spoiled stays, since no sweep can say what was
//! under it, and at least two sweeps are kept in every slice.

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

use crate::deconvolve::{Inverse, band};
use crate::sweep::F1;

/// A slice is left out when a sweep is this much further from the others' middle than they
/// usually are thereabouts, in energy.
const FAR: f64 = 16.0;
/// And only when the difference is more than this much of what's there (−60 dB): sweeps that
/// differ by a hair differ unevenly too, and that's not a spoiled slice.
const HAIR: f64 = 1e-6;
/// A frame is said to be spoiled when it holds this much of what the sweep's worst frame does.
const SHOWN: f64 = 0.01;
/// Spoiled stretches closer than this are said as one, seconds.
const TOGETHER: f64 = 0.1;
/// Nor when it's this far under what's there on average (−100 dB): in digital silence the
/// sweeps differ only by their rounding.
const ROUNDING: f64 = 1e-10;
/// A slice's length, seconds, taken up to a power of two samples; they overlap by three quarters.
const SLICE: f64 = 0.04;
/// How much is averaged to say how far a sweep is: frames and bins each side.
const NEAR: (usize, usize) = (1, 2);
/// And to say how far they usually are thereabouts.
const WIDE: (usize, usize) = (6, 6);

/// What [`clean`] found.
pub(crate) struct Cleaned {
    /// To add to the plain average, each channel, as long as the IRs: all zeros where nothing was
    /// left out.
    pub correction: Vec<Vec<f64>>,
    /// Each sweep's share of the band's slices left out, 0 to 1.
    pub share: Vec<f64>,
    /// Each sweep's stretches where what was left out mostly lies, frames into the IR's own time (the
    /// sweep's recording starts at 0; the loudest arrival's sweep starts `pre` frames in).
    pub spans: Vec<Vec<(usize, usize)>>,
}

/// Each cell of `x` (`frames` rows of `bins`) averaged with those `(frames, bins)` each side.
/// Summed afresh for every cell: a running sum loses a quiet cell after a loud one, and says
/// there's nothing there.
fn smooth(x: &[f64], frames: usize, bins: usize, reach: (usize, usize)) -> Vec<f64> {
    let pass = |x: &[f64], len: usize, step: usize, line: &dyn Fn(usize) -> usize, lines: usize, r: usize| {
        let mut out = vec![0.0; x.len()];
        for l in 0..lines {
            let start = line(l);
            for i in 0..len {
                let (a, b) = (i.saturating_sub(r), (i + r + 1).min(len));
                out[start + i * step] = (a..b).map(|j| x[start + j * step]).sum::<f64>() / (b - a) as f64;
            }
        }
        out
    };
    let along = pass(x, bins, 1, &|t| t * bins, frames, reach.1);
    pass(&along, frames, bins, &|k| k, bins, reach.0)
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    let h = v.len() / 2;
    if v.len() % 2 == 1 { v[h] } else { (v[h - 1] + v[h]) / 2.0 }
}

/// The slices of three or more sweeps' IRs (`irs[sweep][channel]`) that are spoiled, and what
/// that does to their average. `sweep` is the sweep they were deconvolved by, at `rate`.
pub(crate) fn clean(
    irs: &[&Vec<Vec<f64>>],
    sweep: &[f64],
    rate: f64,
    planner: &mut RealFftPlanner<f64>,
) -> Cleaned {
    let sweeps = irs.len();
    let channels = irs[0].len();
    let win = irs[0][0].len();
    let long = win + sweep.len();
    let n = long.next_power_of_two();
    let mut nf = ((SLICE * rate) as usize).next_power_of_two();
    nf = nf.max(64);
    let hop = nf / 4;
    // Frames start before the first sample, so every sample is under as many.
    let frames = (long + nf) / hop;
    let bins = nf / 2 + 1;
    let cells = frames * bins;
    let hann: Vec<f64> =
        (0..nf).map(|i| 0.5 - 0.5 * libm::cos(2.0 * std::f64::consts::PI * i as f64 / nf as f64)).collect();
    let at = |t: usize, i: usize| (t * hop + i) as i64 - (nf - hop) as i64;

    // Each sweep's recording again, lined up, in slices: `z[sweep][channel][cell]`, in single
    // precision to halve what many long sweeps take (its rounding is some 140 dB under what's
    // there, and only what's left out is worked from it).
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let spectrum = |x: &[f64]| {
        let mut buf = vec![0.0; n];
        buf[..x.len()].copy_from_slice(x);
        let mut out = fwd.make_output_vec();
        fwd.process(&mut buf, &mut out).expect("fft sizes");
        out
    };
    let played = spectrum(sweep);
    let short = planner.plan_fft_forward(nf);
    let z: Vec<Vec<Vec<Complex<f32>>>> = irs
        .iter()
        .map(|ir| {
            ir.iter()
                .map(|c| {
                    let mut s = spectrum(c);
                    for (v, p) in s.iter_mut().zip(&played) {
                        *v *= p / n as f64;
                    }
                    s[0].im = 0.0;
                    if let Some(l) = s.last_mut() {
                        l.im = 0.0;
                    }
                    let mut again = vec![0.0; n];
                    inv.process(&mut s, &mut again).expect("fft sizes");
                    let mut out: Vec<Complex<f32>> = Vec::with_capacity(cells);
                    let mut buf = short.make_input_vec();
                    let mut spec = short.make_output_vec();
                    for t in 0..frames {
                        for (i, v) in buf.iter_mut().enumerate() {
                            let m = at(t, i);
                            *v =
                                if m >= 0 && (m as usize) < long { again[m as usize] * hann[i] } else { 0.0 };
                        }
                        short.process(&mut buf, &mut spec).expect("fft sizes");
                        out.extend(spec.iter().map(|v| Complex::new(v.re as f32, v.im as f32)));
                    }
                    out
                })
                .collect()
        })
        .collect();

    let wide = |v: Complex<f32>| Complex::new(v.re as f64, v.im as f64);

    // How far each sweep is from their middle, and how strong the middle is.
    let mut far = vec![vec![0.0; cells]; sweeps];
    let mut there = vec![0.0; cells];
    let mut scratch = vec![0.0; sweeps];
    for c in 0..channels {
        for cell in 0..cells {
            for (v, s) in scratch.iter_mut().zip(&z) {
                *v = s[c][cell].re as f64;
            }
            let re = median(&mut scratch);
            for (v, s) in scratch.iter_mut().zip(&z) {
                *v = s[c][cell].im as f64;
            }
            let middle = Complex::new(re, median(&mut scratch));
            for (f, s) in far.iter_mut().zip(&z) {
                f[cell] += (wide(s[c][cell]) - middle).norm_sqr();
            }
            there[cell] += middle.norm_sqr();
        }
    }
    let near: Vec<Vec<f64>> = far.iter().map(|f| smooth(f, frames, bins, NEAR)).collect();
    let usual: Vec<f64> = (0..cells)
        .map(|cell| {
            for (v, s) in scratch.iter_mut().zip(&near) {
                *v = s[cell];
            }
            median(&mut scratch)
        })
        .collect();
    let usual = smooth(&usual, frames, bins, WIDE);
    let there = smooth(&there, frames, bins, NEAR);

    // The slices left out, and the correction they make to the average.
    let hz = |k: usize| k as f64 * rate / nf as f64;
    let inside: Vec<bool> = (0..bins).map(|k| hz(k) >= F1 && band(hz(k), rate) > 0.0).collect();
    let mut change = vec![vec![Complex::new(0.0, 0.0); cells]; channels];
    let mut left = vec![0usize; sweeps];
    // How much of each sweep's difference was left out, frame by frame.
    let mut in_frame = vec![vec![0.0f64; frames]; sweeps];
    let mut order: Vec<usize> = (0..sweeps).collect();
    let floor = (ROUNDING * there.iter().sum::<f64>() / cells as f64).max(1e-30);
    for cell in 0..cells {
        let (t, k) = (cell / bins, cell % bins);
        if !inside[k] {
            continue;
        }
        let bar = (FAR * usual[cell]).max(HAIR * there[cell]).max(floor);
        if near.iter().all(|s| s[cell] <= bar) {
            continue;
        }
        order.sort_by(|a, b| near[*a][cell].total_cmp(&near[*b][cell]));
        // The nearest two are kept whatever they are.
        let keep = 2 + order[2..].iter().filter(|s| near[**s][cell] <= bar).count();
        if keep == sweeps {
            continue;
        }
        for s in &order[keep..] {
            left[*s] += 1;
            in_frame[*s][t] += far[*s][cell];
        }
        for c in 0..channels {
            let all: Complex<f64> =
                (0..sweeps).map(|s| wide(z[s][c][cell])).sum::<Complex<f64>>() / sweeps as f64;
            let kept: Complex<f64> =
                order[..keep].iter().map(|s| wide(z[*s][c][cell])).sum::<Complex<f64>>() / keep as f64;
            change[c][cell] = kept - all;
        }
    }

    let banded = frames * inside.iter().filter(|i| **i).count();
    let share = left.iter().map(|l| *l as f64 / banded.max(1) as f64).collect();
    let spans = in_frame
        .iter()
        .map(|f| {
            let mut out: Vec<(usize, usize)> = vec![];
            // Where it was spoiled is where what was left out is: a frame counts when it holds
            // a hundredth of what the sweep's worst does.
            let most = f.iter().copied().fold(0.0, f64::max);
            for (t, _) in f.iter().enumerate().filter(|(_, e)| most > 0.0 && **e >= SHOWN * most) {
                let a = at(t, 0).max(0) as usize;
                let b = (at(t, nf).max(0) as usize).min(long);
                match out.last_mut() {
                    Some(last) if a <= last.1 + (TOGETHER * rate) as usize => last.1 = last.1.max(b),
                    _ => out.push((a, b)),
                }
            }
            out
        })
        .collect();
    if left.iter().all(|l| *l == 0) {
        return Cleaned { correction: vec![vec![0.0; win]; channels], share, spans };
    }

    // The change put back together in time, and deconvolved.
    let back = planner.plan_fft_inverse(nf);
    let overlap: f64 = (0..4).map(|q| hann[q * hop] * hann[q * hop]).sum();
    let size = (long + sweep.len()).next_power_of_two();
    let by = Inverse::new(sweep, size, rate, planner);
    let correction = change
        .iter()
        .map(|d| {
            let mut time = vec![0.0; long];
            let mut spec = back.make_input_vec();
            let mut buf = back.make_output_vec();
            for t in 0..frames {
                let slice = &d[t * bins..(t + 1) * bins];
                if slice.iter().all(|v| v.re == 0.0 && v.im == 0.0) {
                    continue;
                }
                spec.copy_from_slice(slice);
                spec[0].im = 0.0;
                spec[bins - 1].im = 0.0;
                back.process(&mut spec, &mut buf).expect("fft sizes");
                for (i, v) in buf.iter().enumerate() {
                    let m = at(t, i);
                    if m >= 0 && (m as usize) < long {
                        time[m as usize] += v * hann[i] / (nf as f64 * overlap);
                    }
                }
            }
            let mut ir = by.run(&time);
            ir.truncate(win);
            ir
        })
        .collect();
    Cleaned { correction, share, spans }
}
