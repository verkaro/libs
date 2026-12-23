//! Two signals laid over each other, one moved and scaled to fit, and what's left between them.

use std::f64::consts::{PI, TAU};

use realfft::RealFftPlanner;

/// The most samples a fraction of one is found on.
const STRETCH: usize = 1 << 17;
/// Half the length of the filter that moves a signal by a part of a sample.
const HALF: usize = 64;

/// How `b` lies over `a`, from [`matched`].
#[derive(Clone, Debug, PartialEq)]
pub struct Matched {
    /// How much later `b` is, in samples.
    pub late: f64,
    /// `b` against `a`: under 0 if it's upside down.
    pub gain: f64,
    /// Where in `a` the comparing starts. It goes on for as long as `left` does.
    pub from: usize,
    /// `a`, moved and scaled, taken from `b`.
    pub left: Vec<f64>,
    /// The RMS of `a`, moved and scaled: what `left` is judged against.
    pub of: f64,
}

/// How many whole samples later `b` is than `a`, by their cross-correlation, whichever way up: `None` if
/// either is silent. A steady tone fits over itself every cycle, and the fit with the most in common is
/// the one given.
pub fn lateness(a: &[f64], b: &[f64]) -> Option<i64> {
    if [a, b].iter().any(|x| x.iter().all(|v| *v == 0.0)) {
        return None;
    }
    let n = (a.len() + b.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f64>::new();
    let (there, back) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let of = |x: &[f64]| {
        let mut t = x.to_vec();
        t.resize(n, 0.0);
        let mut s = there.make_output_vec();
        there.process(&mut t, &mut s).expect("sizes from the plan");
        s
    };
    let mut both = of(b);
    both.iter_mut().zip(of(a)).for_each(|(b, a)| *b *= a.conj());
    // Real by rights, at both ends.
    both[0].im = 0.0;
    both[n / 2].im = 0.0;
    let mut t = back.make_output_vec();
    back.process(&mut both, &mut t).expect("sizes from the plan");
    let at = crate::measure::peak_at(&t);
    Some(if at < b.len() { at as i64 } else { at as i64 - n as i64 })
}

/// `x` at `k − part`, for a `part` of a sample: a sinc through a Kaiser window, 100 dB down and more
/// to nine tenths of Nyquist. Within `HALF` of either end there isn't enough of `x` for it.
fn moved(x: &[f64], part: f64) -> Vec<f64> {
    // The Bessel function I0, by its series.
    let i0 = |v: f64| {
        let (mut sum, mut term, mut k) = (1.0, 1.0, 1.0);
        while term > 1e-17 * sum {
            term *= (v / (2.0 * k)).powi(2);
            sum += term;
            k += 1.0;
        }
        sum
    };
    let half = HALF as f64;
    let taps: Vec<f64> = (-(HALF as i64)..=HALF as i64)
        .map(|k| {
            let t = k as f64 - part;
            let sinc = if t.abs() < 1e-12 { 1.0 } else { libm::sin(PI * t) / (PI * t) };
            sinc * i0(12.0 * (1.0 - (t / half).powi(2)).max(0.0).sqrt()) / i0(12.0)
        })
        .collect();
    (0..x.len())
        .map(|k| {
            let Some(from) = k.checked_sub(HALF).filter(|_| k + HALF < x.len()) else { return 0.0 };
            x[from..=k + HALF].iter().rev().zip(&taps).map(|(x, h)| x * h).sum()
        })
        .collect()
}

/// How much later `b` is than `a`, both the same stretch and already within a sample: the slope of the
/// phase between them, by where they're both loudest.
fn slope(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len();
    let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
    let of = |x: &[f64]| {
        let fade = |k: usize| 0.5 - 0.5 * libm::cos(TAU * k as f64 / n as f64);
        let mut t: Vec<f64> = x.iter().enumerate().map(|(k, v)| v * fade(k)).collect();
        let mut s = fft.make_output_vec();
        fft.process(&mut t, &mut s).expect("sizes from the plan");
        s
    };
    let (mut up, mut down) = (0.0, 0.0);
    for (k, (a, b)) in of(a).iter().zip(of(b)).enumerate() {
        let (c, w) = (b * a.conj(), TAU * k as f64 / n as f64);
        (up, down) = (up - c.norm() * w * libm::atan2(c.im, c.re), down + c.norm() * w * w);
    }
    if down > 0.0 { up / down } else { 0.0 }
}

/// `b` laid over `a`: moved by `late` samples and scaled by `gain`, or by what fits best where they're
/// `None`. A part of a sample is counted only where it leaves at least 1 dB less, since a filter isn't a
/// delay. `None` where either is silent and there's a fit to find, or where they don't overlap.
pub fn matched(a: &[f64], b: &[f64], late: Option<i64>, gain: Option<f64>) -> Option<Matched> {
    let whole = match late {
        Some(l) => l,
        None => lateness(a, b)?,
    };
    let from = (-whole).max(0) as usize;
    let to = (b.len() as i64 - whole).min(a.len() as i64);
    let n = usize::try_from(to - from as i64).ok().filter(|n| *n > 0)?;
    let (over, under) = (&a[from..from + n], &b[(from as i64 + whole) as usize..][..n]);
    let fit = |a: &[f64], b: &[f64]| {
        let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
        gain.or_else(|| Some(dot(a, b) / dot(a, a)).filter(|g| g.is_finite()))
    };
    let less = |a: &[f64], b: &[f64], g: f64| a.iter().zip(b).map(|(a, b)| b - g * a).collect::<Vec<f64>>();
    let rms = crate::measure::rms;
    let g = fit(over, under)?;
    let left = less(over, under, g);
    let mut out = Matched { late: whole as f64, gain: g, from, of: g.abs() * rms(over), left };

    // The loudest stretch, for a part of a sample.
    let inner = HALF..n.saturating_sub(HALF);
    if late.is_some() || inner.len() < 4 * HALF || rms(&out.left) == 0.0 {
        return Some(out);
    }
    let len = inner.len().min(STRETCH);
    let start = inner
        .clone()
        .step_by(len)
        .filter(|s| s + len <= inner.end)
        .max_by(|i, j| rms(&over[*i..*i + len]).total_cmp(&rms(&over[*j..*j + len])))
        .unwrap_or(inner.start);
    let (near, there) = (&over[start - HALF..start + len + HALF], &under[start..start + len]);
    let up: Vec<f64> = there.iter().map(|v| v * g.signum()).collect();
    let mut part = 0.0;
    for _ in 0..4 {
        part += slope(&moved(near, part)[HALF..HALF + len], &up);
        // Not a delay: the whole samples were right.
        if !(-1.0..=1.0).contains(&part) {
            return Some(out);
        }
    }
    let over = &moved(over, part)[inner.clone()];
    let under = &under[inner.clone()];
    let Some(g) = fit(over, under) else { return Some(out) };
    let left = less(over, under, g);
    if rms(&left) < 0.89 * rms(&out.left[inner]) {
        out =
            Matched { late: whole as f64 + part, gain: g, from: from + HALF, of: g.abs() * rms(over), left };
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::measure::rms;
    use crate::signal::noise;

    /// Noise with nothing over an eighth of the rate, so that a part of a sample is well defined.
    fn soft(n: usize) -> Vec<f64> {
        let mut x = noise(n, 0.2, 7);
        for _ in 0..4 {
            let mut z = 0.0;
            x.iter_mut().for_each(|v| {
                z += 0.3 * (*v - z);
                *v = z;
            });
        }
        x
    }

    #[test]
    fn a_late_quiet_and_upside_down_copy_is_nothing_new() {
        let a = noise(20_000, 0.2, 5);
        for (late, gain) in [(0i64, 1.0), (371, 0.25), (-80, -0.5)] {
            let b: Vec<f64> =
                (0..20_000).map(|k| gain * a.get((k - late) as usize).copied().unwrap_or(0.0)).collect();
            let m = matched(&a, &b, None, None).unwrap();
            assert_eq!(m.late, late as f64);
            assert!((m.gain - gain).abs() < 1e-12);
            assert!(rms(&m.left) < 1e-15, "{:e}", rms(&m.left));
            assert_eq!(m.from, (-late).max(0) as usize);
        }
    }

    #[test]
    fn a_part_of_a_sample_is_found() {
        let a = soft(20_000);
        for part in [0.5, -0.31, 0.01] {
            let b: Vec<f64> = [vec![0.0; 100], moved(&a, part)].concat();
            let m = matched(&a, &b[..20_000], None, None).unwrap();
            assert!((m.late - 100.0 - part).abs() < 1e-3, "{part}: {}", m.late);
            // The ends of `moved` are where the two do differ.
            let mid = &m.left[200..19_000];
            assert!(rms(mid) < 1e-4 * m.of, "{part}: {:e}", rms(mid) / m.of);
        }
    }

    #[test]
    fn whats_added_is_whats_left() {
        let a = noise(48_000, 0.2, 5);
        let hum = crate::signal::sine(50.0, 1e-4, 48_000, 48_000);
        let b: Vec<f64> = a.iter().zip(&hum).map(|(a, h)| 0.5 * a + h).collect();
        let m = matched(&a, &b, None, None).unwrap();
        assert_eq!(m.late, 0.0);
        assert!((rms(&m.left) / rms(&hum) - 1.0).abs() < 1e-3);
        // Said to be the same level, it isn't.
        let m = matched(&a, &b, Some(0), Some(1.0)).unwrap();
        assert!((rms(&m.left) / (0.5 * rms(&a)) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn theres_no_fit_to_silence_and_none_past_the_end() {
        let a = noise(1000, 0.2, 5);
        assert_eq!(matched(&a, &[0.0; 1000], None, None), None);
        assert_eq!(matched(&a, &a, Some(1000), None), None);
        assert_eq!(matched(&a, &[0.0; 1000], Some(0), None).unwrap().gain, 0.0);
    }
}
