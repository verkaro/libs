//! Output against input: a curve with no memory, the loop one with memory draws, and a
//! compressor's threshold, ratio and knee fitted to its levels.

/// The output where the input is `at`, from every place `x` passes it, on a line between the two
/// samples there: the mean of them all, and the furthest two lie apart (nothing, for a curve with no
/// memory). `None` if `x` never passes it.
pub fn transfer(x: &[f64], y: &[f64], at: f64) -> Option<(f64, f64)> {
    let (mut sum, mut n, mut lo, mut hi) = (0.0, 0usize, f64::MAX, f64::MIN);
    for (x, y) in x.windows(2).zip(y.windows(2)) {
        if (x[0] <= at && at < x[1]) || (x[1] <= at && at < x[0]) {
            let v = y[0] + (y[1] - y[0]) * (at - x[0]) / (x[1] - x[0]);
            (sum, n, lo, hi) = (sum + v, n + 1, lo.min(v), hi.max(v));
        }
    }
    (n > 0).then_some((sum / n as f64, hi - lo))
}

/// The area of the loop `y` draws against `x` over a whole number of `x`'s cycles, for all of them
/// together: zero for a curve with no memory ([`crate::signal::loop_tone`]).
pub fn loop_area(x: &[f64], y: &[f64]) -> f64 {
    let n = x.len().min(y.len());
    0.5 * (0..n).map(|i| x[i] * y[(i + 1) % n] - x[(i + 1) % n] * y[i]).sum::<f64>().abs()
}

/// What [`fit_knee`] found, in dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    pub threshold: f64,
    /// Input dB for each dB of output over the knee; infinite for a limiter.
    pub ratio: f64,
    /// The knee's whole width, centred on the threshold.
    pub knee: f64,
    /// The gain under the knee.
    pub gain: f64,
    /// The furthest a point lies from the fit.
    pub worst: f64,
}

/// Two lines and a quadratic join fitted to a static curve, `(in, out)` in dB: unity (and a gain)
/// under the knee, `1/ratio` over it. By least squares: the gain and the ratio worked out for each
/// threshold and knee tried, on a grid and then ever closer. `None` for fewer than five points, or a
/// curve that never bends down.
pub fn fit_knee(curve: &[(f64, f64)]) -> Option<Fit> {
    if curve.len() < 5 {
        return None;
    }
    // The bend at a threshold and a knee, for a slope of 1 over it.
    let bend = |x: f64, t: f64, w: f64| {
        let d = x - t;
        if d <= -0.5 * w {
            0.0
        } else if d < 0.5 * w {
            (d + 0.5 * w) * (d + 0.5 * w) / (2.0 * w)
        } else {
            d
        }
    };
    // out − in = gain − slope · bend: a line through (bend, out − in).
    let line = |t: f64, w: f64| {
        let n = curve.len() as f64;
        let (mut b, mut d, mut bb, mut bd) = (0.0, 0.0, 0.0, 0.0);
        for &(x, y) in curve {
            let (v, e) = (bend(x, t, w), y - x);
            (b, d, bb, bd) = (b + v, d + e, bb + v * v, bd + v * e);
        }
        let den = n * bb - b * b;
        if den < 1e-9 {
            return (f64::INFINITY, 0.0, 0.0);
        }
        let slope = -(n * bd - b * d) / den;
        let gain = (d + slope * b) / n;
        let off = curve.iter().map(|&(x, y)| y - x - gain + slope * bend(x, t, w));
        (off.map(|e| e * e).sum::<f64>(), gain, slope)
    };
    let lo = curve.iter().fold(f64::MAX, |m, p| m.min(p.0));
    let hi = curve.iter().fold(f64::MIN, |m, p| m.max(p.0));
    let steps = ((hi - lo) as usize).clamp(4, 200);
    let mut best = (f64::INFINITY, lo, 0.0);
    for i in 0..=steps {
        for w in 0..=30 {
            let (t, w) = (lo + (hi - lo) * i as f64 / steps as f64, w as f64);
            let e = line(t, w).0;
            if e < best.0 {
                best = (e, t, w);
            }
        }
    }
    let mut size = (hi - lo) / steps as f64;
    while size > 1e-6 {
        let (_, t, w) = best;
        let mut moved = false;
        for (dt, dw) in [
            (1.0, 0.0),
            (-1.0, 0.0),
            (0.0, 1.0),
            (0.0, -1.0),
            (1.0, 2.0),
            (-1.0, -2.0),
            (1.0, -2.0),
            (-1.0, 2.0),
        ] {
            let (t, w) = (t + dt * size, (w + dw * size).max(0.0));
            let e = line(t, w).0;
            if e < best.0 {
                best = (e, t, w);
                moved = true;
            }
        }
        if !moved {
            size *= 0.5;
        }
    }
    let (_, threshold, knee) = best;
    let (_, gain, slope) = line(threshold, knee);
    if slope < 0.01 {
        return None;
    }
    let worst = curve
        .iter()
        .map(|&(x, y)| (y - x - gain + slope * bend(x, threshold, knee)).abs())
        .fold(0.0, f64::max);
    let ratio = if slope > 1.0 - 1e-6 { f64::INFINITY } else { 1.0 / (1.0 - slope) };
    Some(Fit { threshold, ratio, knee, gain, worst })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::loop_tone;

    #[test]
    fn a_curve_is_read_off_its_loop_and_the_loop_is_shut() {
        let cubic = |x: f64| x - x * x * x / 3.0;
        for (rate, hz, n) in
            [(44_100, 20.0, 2205), (48_000, 20.0, 2400), (44_100, 1000.0, 441), (96_000, 1000.0, 96)]
        {
            let x = loop_tone(hz, 0.9, 100, n, rate).split_off(100);
            for clip in [false, true] {
                let y: Vec<f64> =
                    x.iter().map(|&x| if clip { x.clamp(-0.5, 0.5) } else { cubic(x) }).collect();
                let a = loop_area(&x, &y);
                assert!(a < 1e-9, "{rate} {hz} {clip}: {a:e}");
                for at in [-0.85, -0.6, -0.1, 0.0, 0.3, 0.7] {
                    let want = if clip { f64::clamp(at, -0.5, 0.5) } else { cubic(at) };
                    let (got, apart) = transfer(&x, &y, at).unwrap();
                    // 1 kHz takes steps of a tenth, so a line between two is further off the curve.
                    let near = if hz == 20.0 { 1e-5 } else { 0.01 };
                    assert!((got - want).abs() < near && apart < near, "{at}: {got} against {want}");
                }
                assert_eq!(transfer(&x, &y, 0.95), None);
            }
        }
    }

    #[test]
    fn a_late_curve_opens_its_loop() {
        // Late by d, an amplitude a: an ellipse of area π·a²·sin(w·d).
        let (rate, n, d) = (48_000, 2400, 24);
        let x = loop_tone(20.0, 0.5, 0, n, rate);
        let y: Vec<f64> = (0..n).map(|k| x[(k + n - d) % n]).collect();
        let want = std::f64::consts::PI * 0.25 * libm::sin(std::f64::consts::TAU * d as f64 / n as f64);
        let got = loop_area(&x, &y);
        // The straight lines between the samples cut the corners by 1 part in a million.
        assert!((got / want - 1.0).abs() < 1e-5, "{got} against {want}");
    }

    #[test]
    fn a_knee_is_fitted_to_its_figures() {
        for (t, r, w, g) in [(-20.0, 4.0, 0.0, 0.0), (-18.3, 2.0, 6.0, 3.0), (-30.5, 20.0, 12.0, -1.0)] {
            let curve: Vec<(f64, f64)> = (-80..=0)
                .map(|x| {
                    let d = x as f64 - t;
                    let over = if d.abs() < 0.5 * w {
                        (d + 0.5 * w) * (d + 0.5 * w) / (2.0 * w)
                    } else {
                        d.max(0.0)
                    };
                    (x as f64, x as f64 + g - (1.0 - 1.0 / r) * over)
                })
                .collect();
            let f = fit_knee(&curve).unwrap();
            assert!((f.threshold - t).abs() < 0.1, "{f:?}");
            assert!((f.ratio / r - 1.0).abs() < 0.01, "{f:?}");
            assert!((f.knee - w).abs() < 0.5, "{f:?}");
            assert!((f.gain - g).abs() < 0.01 && f.worst < 0.01, "{f:?}");
        }
        let straight: Vec<(f64, f64)> = (-80..=0).map(|x| (x as f64, x as f64 - 3.0)).collect();
        assert_eq!(fit_knee(&straight), None);
        let limited: Vec<(f64, f64)> = (-80..=0).map(|x| (x as f64, (x as f64).min(-10.0))).collect();
        assert_eq!(fit_knee(&limited).unwrap().ratio, f64::INFINITY);
    }
}
