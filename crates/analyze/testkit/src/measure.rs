//! Measurements. The tone, THD, spectrum, products and nulls are here with what else is read off
//! steady tones; the rest, added 2026-12-22 for `analyze-probe`, is by what it reads:
//!
//! - `response`: an impulse's response: gain, phase and delay at any frequency, and the latency.
//! - `curve`: output against input: the transfer curve, the loop it draws, a compressor's
//!   threshold, ratio and knee fitted.
//! - `movement`: a tone's level and phase over time, and the rate and depth of what moves.
//!
//! And two for looking at any sound, not only a probe's (assay's milestone 3, 2026-12-23):
//!
//! - `window`: a spectrum through a window, and the tones in it, on a bin or not.
//! - `matched`: two signals laid over each other, moved and scaled to fit, and what's left.
//!
//! And two for a finished sound, a print or a sketch (`../dexter-family/BRIEF-assay-prints.md`, its
//! step P1, 2026-12-23):
//!
//! - `ticks`: what stands out for a millisecond, and how loud a tick would have to be to be found.
//! - `made`: how it begins and ends, when it has fallen away, and the gaps in it.

use std::f64::consts::TAU;

mod curve;
mod made;
mod matched;
mod movement;
mod response;
mod ticks;
mod window;

pub use curve::{Fit, fit_knee, loop_area, transfer};
pub use made::{Gap, begins, ends, falls_by, not_a_number, silences};
pub use matched::{Matched, lateness, matched};
pub use movement::{Modulation, cents, envelope, modulation, track};
pub use response::{Response, latency, response};
pub use ticks::{START_SECS, TICK_FLOOR_DB, Tick, Ticks, ticks};
pub use window::{Spectrum, Tone, Window, phasor};

/// A tone's amplitude and phase at `hz` in `x[from..from + len]`: one bin of a DFT, exact for
/// whole cycles.
pub fn tone(x: &[f64], hz: f64, rate: u32, from: usize, len: usize) -> (f64, f64) {
    let w = TAU * hz / rate as f64;
    let (mut re, mut im) = (0.0, 0.0);
    for (k, v) in x[from..from + len].iter().enumerate() {
        let a = w * (from + k) as f64;
        re += v * libm::cos(a);
        im -= v * libm::sin(a);
    }
    let (re, im) = (2.0 * re / len as f64, 2.0 * im / len as f64);
    ((re * re + im * im).sqrt(), libm::atan2(im, re))
}

/// Total harmonic distortion at `hz`: the harmonics from the second up to Nyquist, against the
/// fundamental, as a ratio (0.01 is 1%).
pub fn thd(x: &[f64], hz: f64, rate: u32, from: usize, len: usize) -> f64 {
    let fundamental = tone(x, hz, rate, from, len).0;
    let mut sum = 0.0;
    let mut k = 2.0;
    while k * hz < rate as f64 / 2.0 {
        let a = tone(x, k * hz, rate, from, len).0;
        sum += a * a;
        k += 1.0;
    }
    sum.sqrt() / fundamental
}

/// The magnitude spectrum of `x` (as many samples as given) as amplitudes: bin `k` is
/// `k · rate / len` Hz, a sine of amplitude `a` on a bin reads `a`.
pub fn spectrum(x: &[f64]) -> Vec<f64> {
    let n = x.len();
    let mut planner = realfft::RealFftPlanner::<f64>::new();
    let fft = planner.plan_fft_forward(n);
    let mut input = x.to_vec();
    let mut out = fft.make_output_vec();
    fft.process(&mut input, &mut out).expect("sizes from the plan");
    out.iter().map(|c| 2.0 * c.norm() / n as f64).collect()
}

/// The largest product in `x` that isn't `hz` or one of its harmonics, against `hz`'s own
/// amplitude, as a ratio: `x` a whole number of `hz`'s periods, so every harmonic sits on a
/// bin. Bins within `guard` of a harmonic aren't counted, nor anything below 20 Hz (DC, and a
/// high-pass settling: not products anyone hears).
pub fn worst_product(x: &[f64], hz: f64, rate: u32, guard: usize) -> (f64, f64) {
    worst_product_below(x, hz, rate, guard, rate as f64)
}

/// [`worst_product`], counting only what's at `below` Hz or under: for a process run at twice the
/// rate, whose half-band promises nothing between 20 kHz and Nyquist.
pub fn worst_product_below(x: &[f64], hz: f64, rate: u32, guard: usize, below: f64) -> (f64, f64) {
    let s = spectrum(x);
    let bin = rate as f64 / x.len() as f64;
    let h = (hz / bin).round() as usize;
    let fundamental = s[h];
    let audible = (20.0 / bin).ceil() as usize;
    let top = (below / bin).floor() as usize;
    let mut worst = (0.0, 0.0);
    for (k, &a) in s.iter().enumerate().take(top + 1).skip(audible.max(guard + 1)) {
        let m = (k + h / 2) / h;
        let harmonic = m >= 1 && k.abs_diff(m * h) <= guard;
        if !harmonic && a > worst.0 {
            worst = (a, k as f64 * bin);
        }
    }
    (worst.0 / fundamental, worst.1)
}

/// The largest difference between two signals, as a level.
pub fn null(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).fold(0.0f64, |w, (x, y)| w.max((x - y).abs()))
}

/// A tone's fundamental and its harmonics up to Nyquist, `most` of them at the most, each its
/// amplitude and phase as [`tone`] reads them: the fundamental is the first.
pub fn harmonics(x: &[f64], hz: f64, rate: u32, from: usize, len: usize, most: usize) -> Vec<(f64, f64)> {
    (1..=most)
        .map(|n| n as f64 * hz)
        .take_while(|f| *f < rate as f64 / 2.0)
        .map(|f| tone(x, f, rate, from, len))
        .collect()
}

/// The even harmonics' level and the odd ones' (the third up), of [`harmonics`]' list: each the root
/// of its squares' sum.
pub fn even_odd(harmonics: &[(f64, f64)]) -> (f64, f64) {
    let sum = |first: usize| harmonics.iter().skip(first).step_by(2).map(|h| h.0 * h.0).sum::<f64>().sqrt();
    (sum(1), sum(2))
}

/// THD+N at `hz`: everything that's neither the fundamental nor DC, against the fundamental, as a
/// ratio. To Nyquist, unweighted.
pub fn thd_n(x: &[f64], hz: f64, rate: u32, from: usize, len: usize) -> f64 {
    let (a, phase) = tone(x, hz, rate, from, len);
    let (w, mean) = (TAU * hz / rate as f64, dc(&x[from..from + len]));
    let rest = |k: usize| x[k] - mean - a * libm::cos(w * k as f64 + phase);
    let power = (from..from + len).map(|k| rest(k) * rest(k)).sum::<f64>() / len as f64;
    (2.0 * power).sqrt() / a
}

/// The level around `hz` that isn't `tone`'s nor its harmonics': the RMS of bins a few to either side,
/// in the same window. What a reading at `hz` stands on: noise, or a level still moving.
pub fn beside(x: &[f64], hz: f64, tone_hz: f64, rate: u32, from: usize, len: usize) -> f64 {
    let bin = rate as f64 / len as f64;
    let near: Vec<f64> = [-7.0, -5.0, -3.0, -2.0, 2.0, 3.0, 5.0, 7.0]
        .iter()
        .map(|k| hz + k * bin)
        .filter(|f| *f > 0.5 * bin && *f < rate as f64 / 2.0 - 0.5 * bin)
        .filter(|f| (f / tone_hz - (f / tone_hz).round()).abs() * tone_hz > 0.5 * bin)
        .map(|f| tone(x, f, rate, from, len).0)
        .collect();
    rms(&near)
}

/// The products of the second and third order that two tones make: each its frequency and its
/// amplitude, those under Nyquist, lowest first.
pub fn products(x: &[f64], low: f64, high: f64, rate: u32, from: usize, len: usize) -> Vec<(f64, f64)> {
    let mut at = vec![];
    for (m, n) in [(1.0, 1.0), (2.0, 1.0), (1.0, 2.0)] {
        for f in [m * low + n * high, (m * low - n * high).abs()] {
            if f > 0.0 && f < rate as f64 / 2.0 {
                at.push((f, tone(x, f, rate, from, len).0));
            }
        }
    }
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    at
}

/// The RMS.
pub fn rms(x: &[f64]) -> f64 {
    if x.is_empty() { 0.0 } else { (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt() }
}

/// The A weighting's gain at `hz`, dB (IEC 61672-1's formula; 0 at 1 kHz).
pub fn a_weighting(hz: f64) -> f64 {
    let f = hz * hz;
    let sq = |c: f64| c * c;
    let top = sq(12_194.217) * f * f;
    let under =
        (f + sq(20.598_997)) * ((f + sq(107.652_65)) * (f + sq(737.862_23))).sqrt() * (f + sq(12_194.217));
    crate::db(top / under) + 2.0
}

/// `x`'s RMS, A-weighted (through a Hann window, so DC and hum keep to their own bins).
pub fn rms_a(x: &[f64], rate: u32) -> f64 {
    let n = x.len() as f64;
    let shaped: Vec<f64> =
        x.iter().enumerate().map(|(k, v)| v * (0.5 - 0.5 * libm::cos(TAU * k as f64 / n))).collect();
    let bins = spectrum(&shaped);
    let power: f64 = bins
        .iter()
        .enumerate()
        .skip(1)
        .map(|(k, a)| 0.5 * a * a * core_units::db_to_power(a_weighting(k as f64 * rate as f64 / n)))
        .sum();
    // The window's own power, 3/8.
    (power / 0.375).sqrt()
}

/// The largest magnitude.
pub fn peak(x: &[f64]) -> f64 {
    x.iter().fold(0.0f64, |w, v| w.max(v.abs()))
}

/// The mean: DC.
pub fn dc(x: &[f64]) -> f64 {
    if x.is_empty() { 0.0 } else { x.iter().sum::<f64>() / x.len() as f64 }
}

/// Where the largest magnitude is.
pub fn peak_at(x: &[f64]) -> usize {
    (0..x.len()).max_by(|&a, &b| x[a].abs().total_cmp(&x[b].abs())).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::sine;

    #[test]
    fn a_tone_reads_its_amplitude_and_thd_its_harmonics() {
        let r = 48_000;
        let x: Vec<f64> = sine(1000.0, 0.5, r as usize, r)
            .iter()
            .zip(sine(3000.0, 0.005, r as usize, r))
            .map(|(a, b)| a + b)
            .collect();
        let (a, _) = tone(&x, 1000.0, r, 0, r as usize);
        assert!((a - 0.5).abs() < 1e-12);
        assert!((thd(&x, 1000.0, r, 0, r as usize) - 0.01).abs() < 1e-9);
    }

    #[test]
    fn a_product_that_isnt_a_harmonic_is_found() {
        let r = 48_000;
        let x: Vec<f64> = sine(15_000.0, 0.5, 4800, r)
            .iter()
            .zip(sine(9000.0, 0.5e-4, 4800, r))
            .zip(sine(30_000.0 - 24_000.0, 0.0, 4800, r))
            .map(|((a, b), c)| a + b + c)
            .collect();
        let (ratio, at) = worst_product(&x, 15_000.0, r, 0);
        assert!((crate::db(ratio) + 80.0).abs() < 0.01, "{}", crate::db(ratio));
        assert_eq!(at, 9000.0);
        // Counted up to it, and not from under it.
        assert_eq!(worst_product_below(&x, 15_000.0, r, 0, 9000.0), (ratio, at));
        assert!(worst_product_below(&x, 15_000.0, r, 0, 8990.0).0 < 1e-9);
    }

    const R: u32 = 48_000;

    /// `y = f(x)` on a sine of `amp`, a second of it.
    fn bent(hz: f64, amp: f64, f: impl Fn(f64) -> f64) -> Vec<f64> {
        sine(hz, amp, R as usize, R).into_iter().map(f).collect()
    }

    #[test]
    fn a_square_makes_a_second_and_a_cube_a_third() {
        let (amp, n) = (0.5, R as usize);
        let h = harmonics(&bent(1000.0, amp, |x| x + 0.1 * x * x), 1000.0, R, 0, n, 10);
        assert_eq!(h.len(), 10);
        assert!((h[1].0 - 0.1 * amp * amp / 2.0).abs() < 1e-13);
        // −cos: half a turn from the sine's square.
        assert!((h[1].1.abs() - std::f64::consts::PI).abs() < 1e-9, "{}", h[1].1);
        let (even, odd) = even_odd(&h);
        assert!(even > 0.01 && odd < 1e-12);
        let h = harmonics(&bent(1000.0, amp, |x| x - x * x * x / 3.0), 1000.0, R, 0, n, 10);
        assert!((h[0].0 - (amp - amp.powi(3) / 4.0)).abs() < 1e-13);
        assert!((h[2].0 - amp.powi(3) / 12.0).abs() < 1e-13);
        let (even, odd) = even_odd(&h);
        assert!(even < 1e-12 && (odd - amp.powi(3) / 12.0).abs() < 1e-13);
    }

    #[test]
    fn thd_n_counts_what_thd_does_and_the_rest_but_not_dc() {
        let n = R as usize;
        let mut x = bent(1000.0, 0.5, |x| x + 0.01);
        assert!(thd_n(&x, 1000.0, R, 0, n) < 1e-10, "{:e}", thd_n(&x, 1000.0, R, 0, n));
        for (v, w) in x.iter_mut().zip(sine(3000.0, 0.005, n, R)) {
            *v += w;
        }
        let harmonic = thd_n(&x, 1000.0, R, 0, n);
        assert!((harmonic - 0.01).abs() < 1e-12);
        for (v, w) in x.iter_mut().zip(sine(1234.0, 0.005, n, R)) {
            *v += w;
        }
        assert!((thd(&x, 1000.0, R, 0, n) - 0.01).abs() < 1e-12);
        assert!((thd_n(&x, 1000.0, R, 0, n) - 0.01 * 2f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn what_a_reading_stands_on_is_the_noise_or_the_moving() {
        let n = R as usize / 5;
        assert!(beside(&sine(1000.0, 1.0, n, R), 1000.0, 1000.0, R, 0, n) < 1e-12);
        // 20 Hz's own harmonics are among the bins near it, and aren't counted.
        let x: Vec<f64> = sine(20.0, 1.0, n, R).iter().map(|x| x * x).collect();
        assert!(beside(&x, 40.0, 20.0, R, 0, n) < 1e-12);
        let hiss = crate::signal::noise(n, 0.001, 2);
        let x: Vec<f64> = sine(1000.0, 1.0, n, R).iter().zip(&hiss).map(|(a, b)| a + b).collect();
        // White noise of RMS s reads 2s/√n in a bin, by its RMS.
        let want = 2.0 * rms(&hiss) / (n as f64).sqrt();
        let got = beside(&x, 1000.0, 1000.0, R, 0, n);
        assert!((0.4..2.5).contains(&(got / want)), "{got:e} against {want:e}");
    }

    #[test]
    fn a_square_makes_the_twins_difference_and_sum() {
        let (n, [a, b]) = (R as usize / 5, crate::signal::smpte(0.5));
        let x: Vec<f64> = crate::signal::twin(a, b, n, R).into_iter().map(|x| x + 0.1 * x * x).collect();
        let p = products(&x, a.0, b.0, R, 0, n);
        assert_eq!(
            p.iter().map(|p| p.0).collect::<Vec<_>>(),
            [6880.0, 6940.0, 7060.0, 7120.0, 13_940.0, 14_060.0]
        );
        for (hz, amp) in p {
            let want = if hz == 6940.0 || hz == 7060.0 { 0.1 * a.1 * b.1 } else { 0.0 };
            assert!((amp - want).abs() < 1e-13, "{hz}: {amp:e} against {want:e}");
        }
    }

    #[test]
    fn a_weighting_is_the_standards() {
        // IEC 61672-1, table 3: nominal frequencies, so the exact ones of the series.
        for (n, want) in [(-15, -39.4), (-10, -19.1), (0, 0.0), (4, 1.2), (10, -2.5), (13, -9.3)] {
            let hz = 1000.0 * libm::pow(10.0, n as f64 / 10.0);
            assert!((a_weighting(hz) - want).abs() < 0.1, "{hz}: {}", a_weighting(hz));
        }
        // A tone reads its RMS, moved by the weighting; DC reads nothing.
        let x: Vec<f64> = sine(100.0, 0.1, R as usize, R).iter().map(|v| v + 0.5).collect();
        let got = crate::db(rms_a(&x, R) / (0.1 / 2f64.sqrt()));
        assert!((got - a_weighting(100.0)).abs() < 0.01, "{got}");
    }
}
