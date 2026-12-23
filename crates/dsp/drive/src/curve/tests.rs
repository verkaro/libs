//! The curves alone (`BRIEF-futz-drive.md`, section 7, "What every voicing passes"): zero at 0,
//! slope 1 there, each antiderivative against a numerical integral, oddness to the bit, and the
//! offset tanh against the FET's own formula, written out here.

use super::*;

/// Drive in dB to the gain `k`, as the unit will take it.
fn k_of(db: f64) -> f64 {
    libm::pow(10.0, db / 20.0)
}

const DRIVES: [f64; 6] = [0.0, 6.0, 12.0, 20.0, 24.0, 30.0];

/// A spread of inputs, both signs, from tiny to far past every knee.
fn inputs() -> Vec<f64> {
    let mut v = vec![0.0];
    for i in 1..=4000 {
        let x = i as f64 * 0.001;
        v.push(x);
        v.push(-x);
    }
    for e in 1..=14 {
        let x = libm::pow(10.0, -(e as f64));
        v.push(x);
        v.push(-x);
    }
    v
}

#[test]
fn zero_at_zero_exactly() {
    for db in DRIVES {
        let k = k_of(db);
        assert_eq!(soft(k, 0.0), 0.0);
        assert_eq!(hard(k, 0.0), 0.0);
        assert_eq!(fold(k, 0.0), 0.0);
        assert_eq!(sine_fold(k, 0.0), 0.0);
        for beta in [0.0, 0.03, 0.3, 0.5] {
            assert_eq!(offset_tanh(k, beta / k, 0.0), 0.0, "{db} dB, β {beta}");
        }
    }
}

/// The slope at 0 by Richardson's extrapolation of the central difference.
fn slope(f: impl Fn(f64) -> f64, h: f64) -> f64 {
    let d = |h: f64| (f(h) - f(-h)) / (2.0 * h);
    (4.0 * d(h / 2.0) - d(h)) / 3.0
}

#[test]
fn slope_at_zero_is_one() {
    for db in DRIVES {
        let k = k_of(db);
        let h = 1e-3 / k;
        let within = |s: f64, what: &str| assert!((s - 1.0).abs() < 1e-12, "{what} at {db} dB: {s}");
        within(slope(|x| soft(k, x), h), "soft");
        within(slope(|x| hard(k, x), h), "hard");
        within(slope(|x| fold(k, x), h), "fold");
        within(slope(|x| sine_fold(k, x), h), "sine fold");
        for beta in [0.03, 0.12, 0.3, 0.5] {
            within(slope(|x| offset_tanh(k, beta / k, x), h), &format!("offset β {beta}"));
        }
    }
}

/// Five-point Gauss-Legendre over `[a, b]`, in `n` equal panels.
fn gauss(f: &impl Fn(f64) -> f64, a: f64, b: f64, n: usize) -> f64 {
    const NODES: [(f64, f64); 3] = [
        (0.0, 0.568_888_888_888_888_9),
        (0.538_469_310_105_683_1, 0.478_628_670_499_366_5),
        (0.906_179_845_938_664, 0.236_926_885_056_189_1),
    ];
    let w = (b - a) / n as f64;
    let mut sum = 0.0;
    for i in 0..n {
        let mid = a + (i as f64 + 0.5) * w;
        for (x, weight) in NODES {
            sum += weight * f(mid + 0.5 * w * x);
            if x != 0.0 {
                sum += weight * f(mid - 0.5 * w * x);
            }
        }
    }
    sum * 0.5 * w
}

/// `F(b) − F(a)` against the integral of `f`, panel by panel between `breaks` (where `f` has a corner).
fn check_anti(what: &str, f: impl Fn(f64) -> f64, anti: impl Fn(f64) -> f64, breaks: &[f64]) {
    let mut at = breaks.to_vec();
    at.sort_by(f64::total_cmp);
    for pair in at.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if b - a < 1e-12 {
            continue;
        }
        let integral = gauss(&f, a, b, 64);
        let diff = anti(b) - anti(a);
        assert!((integral - diff).abs() < 1e-12, "{what} on {a}..{b}: {integral} vs {diff}");
    }
}

/// Breakpoints from −4 to 4 and `extra`, each spread so no panel is wide.
fn breaks(extra: &[f64]) -> Vec<f64> {
    let mut v: Vec<f64> = (-80..=80).map(|i| i as f64 * 0.05).collect();
    v.extend_from_slice(extra);
    v
}

#[test]
fn antiderivatives_are_integrals() {
    for db in DRIVES {
        let k = k_of(db);
        let c = 1.0 / k;
        check_anti("soft", |x| soft(k, x), |x| soft_anti(k, x), &breaks(&[]));
        for beta in [0.0, 0.03, 0.3, 0.5, 1.0] {
            let b = beta / k;
            check_anti("offset", |x| offset_tanh(k, b, x), |x| offset_tanh_anti(k, b, x), &breaks(&[]));
        }
        let n = (4.0 * k) as i32 + 2;
        let corners: Vec<f64> = (-n..=n).map(|i| i as f64 * c).collect();
        check_anti("hard", |x| hard(k, x), |x| hard_anti(k, x), &[breaks(&[]), corners.clone()].concat());
        check_anti("fold", |x| fold(k, x), |x| fold_anti(k, x), &[breaks(&[]), corners].concat());
        check_anti("sine fold", |x| sine_fold(k, x), |x| sine_fold_anti(k, x), &breaks(&[]));
    }
}

#[test]
fn odd_curves_are_odd_to_the_bit() {
    for db in DRIVES {
        let k = k_of(db);
        for x in inputs() {
            assert_eq!(soft(k, -x), -soft(k, x));
            assert_eq!(hard(k, -x), -hard(k, x));
            assert_eq!(fold(k, -x), -fold(k, x));
            assert_eq!(sine_fold(k, -x), -sine_fold(k, x));
            assert_eq!(soft_anti(k, -x), soft_anti(k, x));
            assert_eq!(hard_anti(k, -x), hard_anti(k, x));
            assert_eq!(fold_anti(k, -x), fold_anti(k, x));
            assert_eq!(sine_fold_anti(k, -x), sine_fold_anti(k, x));
        }
    }
}

/// The FET's stage as `dsp-dynamics` had it before it moved here (`863f4d8`, `fet.rs`).
fn fet_before(drive: f64, per_db: f64, offset: f64, v: f64, rho: f64) -> f64 {
    let k = drive * (1.0 + per_db * rho);
    let tb = libm::tanh(k * offset);
    (libm::tanh(k * (v + offset)) - tb) / (k * (1.0 - tb * tb))
}

#[test]
fn offset_tanh_is_the_fet_stage_to_the_bit() {
    // RACK's figures, and a few others.
    for (drive, per_db, offset) in [(0.6, 0.05, 0.05), (0.6, 0.0, 0.0), (1.3, 0.02, 0.2), (4.0, 0.1, 0.4)] {
        for rho in [0.0, 1.0, 6.5, 12.0, 24.0] {
            let k = drive * (1.0 + per_db * rho);
            for x in inputs() {
                assert_eq!(
                    offset_tanh(k, offset, x).to_bits(),
                    fet_before(drive, per_db, offset, x, rho).to_bits(),
                    "drive {drive}, ρ {rho}, x {x}"
                );
            }
        }
    }
}

#[test]
fn offset_tanh_with_no_offset_is_soft_to_the_bit() {
    for db in DRIVES {
        let k = k_of(db);
        for x in inputs() {
            assert_eq!(offset_tanh(k, 0.0, x).to_bits(), soft(k, x).to_bits());
        }
    }
}

#[test]
fn ln_cosh_is_whole_everywhere() {
    // Small: the series u²/2 − u⁴/12 + u⁶/45 − 17u⁸/2520, to the digit.
    for u in [1e-8, 1e-5, 1e-3, 0.01] {
        let series = u * u / 2.0 - libm::pow(u, 4.0) / 12.0 + libm::pow(u, 6.0) / 45.0
            - 17.0 * libm::pow(u, 8.0) / 2520.0;
        assert!((ln_cosh(u) - series).abs() <= 4e-16 * series, "{u}");
    }
    for u in [0.1, 0.5, 1.0, 3.0] {
        let direct = libm::log(libm::cosh(u));
        // `cosh` rounds first, so the direct form is the one that loses digits.
        assert!((ln_cosh(u) - direct).abs() <= 1e-13 * direct, "{u}");
    }
    // Across the join at 10, the two forms agree.
    let a = 10.0 - 1e-12;
    let b = 10.0 + 1e-12;
    assert!((ln_cosh(a) - ln_cosh(b)).abs() < 1e-11);
    let direct = libm::log(libm::cosh(10.0));
    assert!((ln_cosh(10.0) - direct).abs() < 1e-14);
    // Large: no overflow, and u − ln 2.
    for u in [100.0, 1e3, 1e6, 1e300] {
        assert_eq!(ln_cosh(u), u - LN_2);
        assert_eq!(ln_cosh(-u), ln_cosh(u));
    }
    assert_eq!(ln_cosh(0.0), 0.0);
}

#[test]
fn hard_and_fold_are_straight_below_the_knee() {
    for db in DRIVES {
        let k = k_of(db);
        let c = 1.0 / k;
        for i in -100..=100 {
            let x = c * i as f64 / 100.0;
            assert_eq!(hard(k, x), x);
            assert_eq!(fold(k, x), x);
        }
    }
}

#[test]
fn the_fold_has_its_shape() {
    let k = 4.0;
    let c = 1.0 / k;
    let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-15, "{a} vs {b}");
    near(fold(k, c), c);
    near(fold(k, 1.5 * c), 0.5 * c);
    near(fold(k, 2.0 * c), 0.0);
    near(fold(k, 3.0 * c), -c);
    near(fold(k, 4.0 * c), 0.0);
    near(fold(k, 5.0 * c), c);
    near(fold(k, -1.5 * c), -0.5 * c);
    for x in inputs() {
        assert!((fold(k, x + 4.0 * c) - fold(k, x)).abs() < 1e-12);
        assert!(fold(k, x).abs() <= c * (1.0 + 1e-15));
    }
}

#[test]
fn the_sine_fold_has_its_shape() {
    use std::f64::consts::PI;
    for db in DRIVES {
        let k = k_of(db);
        let c = 1.0 / k;
        let near = |a: f64, b: f64| assert!((a - b).abs() < 1e-14, "{a} vs {b}");
        near(sine_fold(k, 0.5 * PI * c), c);
        near(sine_fold(k, PI * c), 0.0);
        near(sine_fold(k, 1.5 * PI * c), -c);
        near(sine_fold(k, 2.0 * PI * c), 0.0);
        near(sine_fold(k, 2.5 * PI * c), c);
        for x in inputs() {
            assert!(sine_fold(k, x).abs() <= c);
            // The antiderivative's own slope is the curve.
            let h = 1e-3 * c;
            let s = slope(|d| sine_fold_anti(k, x + d), h);
            assert!((s - sine_fold(k, x)).abs() < 1e-9, "{db} dB at {x}: {s}");
        }
    }
}

/// The average is the curve's own, summed the long way, and knowing the antiderivative already
/// changes no bit of it.
#[test]
fn the_average_is_the_curves_over_the_line() {
    let k = 3.0;
    type At = fn(f64, f64) -> f64;
    let curves: [(&str, At, At); 4] = [
        ("soft", soft, soft_anti),
        ("hard", hard, hard_anti),
        ("fold", fold, fold_anti),
        ("sine fold", sine_fold, sine_fold_anti),
    ];
    for (name, f, anti) in curves {
        let (f, anti) = (|x| f(k, x), |x| anti(k, x));
        for (last, u) in
            [(0.0, 0.2), (-0.3, 0.9), (2.0, -2.0), (0.4, 0.4 + 2e-6), (0.4, 0.4 + 5e-7), (0.7, 0.7)]
        {
            let (got, at) = average(f, anti, last, None, u);
            let long = if last == u { f(u) } else { gauss(&f, last, u, 20_000) / (u - last) };
            assert!((got - long).abs() < 1e-8, "{name}, {last} to {u}: {got}, not {long}");
            assert_eq!(at, ((u - last).abs() >= NEAR).then(|| anti(u)), "{name}, {last} to {u}");
            assert_eq!(average(f, anti, last, Some(anti(last)), u), (got, at), "{name}, {last} to {u}");
        }
    }
}

#[test]
fn the_symmetric_curves_are_never_louder() {
    for db in DRIVES {
        let k = k_of(db);
        for x in inputs() {
            // `tanh` of a tiny argument may come back an ulp over it.
            let slack = x.abs() * (1.0 + 4.0 * f64::EPSILON);
            assert!(soft(k, x).abs() <= slack, "soft {db} dB at {x}");
            assert!(hard(k, x).abs() <= x.abs());
            assert!(fold(k, x).abs() <= x.abs());
            assert!(sine_fold(k, x).abs() <= slack, "sine fold {db} dB at {x}");
        }
    }
}

#[test]
fn the_lopsided_lift_is_measured() {
    // The most the offset curve lifts a level, in dB, is the top of `f(x)/x`. At `x = −b` it is
    // `t / (β(1 − t²))` (the brief's figure, +0.005, +0.08, +0.5, +1.4, +5.2 dB), but the top is a
    // little further out, at about −1.5b: measured 2026-12-19, +0.0059, +0.094, +0.579, +1.574,
    // +5.772 dB. It doesn't depend on `k`, since `f_k(x)/x = f_1(kx)/(kx)`.
    let table = [(0.03, 0.0059), (0.12, 0.094), (0.3, 0.579), (0.5, 1.574), (1.0, 5.772)];
    for (beta, top) in table {
        let t = libm::tanh(beta);
        let at_b = 20.0 * libm::log10(t / (beta * (1.0 - t * t)));
        let mut best = f64::MIN;
        for i in 1..200_000 {
            let x = -3.0 * i as f64 / 200_000.0;
            best = best.max(20.0 * libm::log10((offset_tanh(1.0, beta, x) / x).abs()));
        }
        assert!((best - top).abs() < 0.001, "β {beta}: {best} dB, not {top}");
        assert!(best > at_b, "β {beta}");
        for db in DRIVES {
            let k = k_of(db);
            for x in inputs() {
                if x != 0.0 {
                    let g = 20.0 * libm::log10((offset_tanh(k, beta / k, x) / x).abs());
                    assert!(g <= top + 0.001, "β {beta}, {db} dB, x {x}: {g} over {top}");
                }
            }
        }
    }
}
