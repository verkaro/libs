//! Step S8's checks (`BRIEF-lunchbox-libs.md`). One figure of what folds back is read by assay's engine.

use super::*;
use analyze_probe::Plan;
use analyze_testkit::db;
use analyze_testkit::measure::{dc, harmonics, spectrum, tone, worst_product_below};
use analyze_testkit::rigs::Unit as Rig;
use analyze_testkit::signal::{noise, sine, telling};
use core_rng::{between, draw};
use std::f64::consts::{FRAC_PI_2, PI};

const RATE: u32 = 96_000;
const CURVES: [Curve; 2] = [Curve::Tri, Curve::Sine];

fn through(curve: Curve, x: &[f64], gain: f64, bias: f64) -> Vec<f64> {
    let mut f = Fold::new(curve);
    x.iter().map(|&x| f.run(x, gain, bias)).collect()
}

/// The curve with nothing averaged, written out again here.
fn plain(curve: Curve, u: f64) -> f64 {
    match curve {
        Curve::Tri => 1.0 - ((u + 1.0).rem_euclid(4.0) - 2.0).abs(),
        Curve::Sine => libm::sin(u),
    }
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
}

/// Short of the first fold a triangle is a straight line, so what comes out is the mean of two samples:
/// half a sample late, and down at the top by `cos(π·hz/rate)`.
#[test]
fn short_of_the_first_fold_its_the_input_half_a_sample_late() {
    let mut worst = 0.0f64;
    for gain in [0.1, 0.5, 1.0] {
        let x = noise(100_000, 1.0, 3);
        for (y, w) in through(Curve::Tri, &x, gain, 0.0)[1..].iter().zip(x.windows(2)) {
            worst = worst.max((y - gain * 0.5 * (w[0] + w[1])).abs());
        }
    }
    println!("against the mean of two samples: {worst:.1e}");
    assert!(worst < 1e-9, "{worst:e}");

    let n = RATE as usize / 10;
    for hz in [100.0, 1_000.0, 5_000.0, 10_000.0, 20_000.0] {
        let was = db(libm::cos(PI * hz / f64::from(RATE)));
        // Sine's bends a little all the way, so it's read quiet.
        for (curve, amp) in [(Curve::Tri, 1.0), (Curve::Sine, 1e-3)] {
            let x = sine(hz, amp, 2 * n, RATE);
            let (a, was_at) = tone(&x, hz, RATE, n, n);
            let (b, at) = tone(&through(curve, &x, 1.0, 0.0), hz, RATE, n, n);
            let late = (was_at - at).rem_euclid(2.0 * PI) / (2.0 * PI * hz / f64::from(RATE));
            println!("{curve:?} at {hz} Hz: {:.4} dB, {late:.5} samples late", db(b / a));
            assert!((db(b / a) - was).abs() < 0.001, "{curve:?} {hz}: {}", db(b / a));
            assert!((late - Fold::LATENCY).abs() < 1e-4, "{curve:?} {hz}: {late}");
        }
    }
}

/// A slow ramp turns back where the header says, to the sample.
#[test]
fn the_folds_land_where_they_should() {
    const STEP: f64 = 1e-4;
    for (curve, first, apart) in [(Curve::Tri, 1.0, 2.0), (Curve::Sine, FRAC_PI_2, PI)] {
        for (gain, bias) in [(1.0, 0.0), (4.0, 0.0), (2.5, 0.7), (1.0, -0.4)] {
            // From where the first turn is behind it to ten gone by.
            let start = -10.0 / gain;
            let mut f = Fold::new(curve);
            let x = |k: usize| start + k as f64 * STEP;
            let y: Vec<f64> = (0..200_000).map(|k| f.run(x(k), gain, bias)).collect();
            let mut turns = vec![];
            for k in 2..y.len() - 1 {
                if (y[k] - y[k - 1]) * (y[k + 1] - y[k]) < 0.0 {
                    turns.push(gain * x(k) + bias);
                }
            }
            assert!(turns.len() >= 6, "{curve:?} {gain}: {turns:?}");
            for u in turns {
                let folds = (u - first) / apart;
                let off = (folds - folds.round()).abs() * apart;
                assert!(off <= 1.5 * gain * STEP, "{curve:?}, {gain}, {bias}: a turn at {u}");
            }
            let top = y.iter().fold(0.0f64, |m, v| m.max((v + plain(curve, bias)).abs()));
            assert!((top - 1.0).abs() < 1e-3 && top <= 1.0 + 1e-9, "{curve:?} {gain}: {top}");
        }
    }
}

/// Everything moving at once, any distance in a sample: the curve's average along the way, summed the
/// long way, less its bias's.
#[test]
fn it_is_the_curves_average_however_it_moves() {
    const PARTS: usize = 2_000;
    for curve in CURVES {
        let mean = |from: f64, to: f64| {
            let at = |j: usize| plain(curve, from + (to - from) * (j as f64 + 0.5) / PARTS as f64);
            (0..PARTS).map(at).sum::<f64>() / PARTS as f64
        };
        let (mut f, mut u0, mut b0, mut worst) = (Fold::new(curve), 0.0, 0.0, 0.0f64);
        for k in 0..2_000 {
            let of = |what, lo, hi| between(lo, hi, draw(8, 0, k, what));
            let (x, gain, bias) = (of(0, -1.0, 1.0), of(1, -10.0, 10.0), of(2, -2.0, 2.0));
            let u = gain * x + bias;
            let off = (f.run(x, gain, bias) - (mean(u0, u) - mean(b0, bias))).abs();
            assert!(off < 1e-4, "{curve:?} at {k}: {off:e}");
            (u0, b0, worst) = (u, bias, worst.max(off));
        }
        println!("{curve:?} against the average summed the long way: {worst:.1e}");
    }
}

/// A bias alone is silence, to the bit, still or moving, and from the first silent sample but one after
/// a sound.
#[test]
fn a_bias_alone_is_nothing() {
    for curve in CURVES {
        let mut f = Fold::new(curve);
        for k in 0..100_000u64 {
            let of = |what, hi: f64| between(-hi, hi, draw(5, 0, k, what));
            // Still for a while, and then thrown about.
            let bias = if k % 200 < 100 { 0.37 } else { of(0, 3.0) };
            assert_eq!(f.run(0.0, of(1, 10.0), bias), 0.0, "{curve:?} {k}");
        }
        noise(1_000, 1.0, 2).into_iter().for_each(|x| {
            f.run(x, 4.0, 0.3);
        });
        f.run(0.0, 4.0, 0.3);
        assert_eq!(f.run(0.0, 4.0, 0.3), 0.0);
    }
}

/// With no bias a fold is even-handed: odd harmonics alone, and no DC. A bias brings in both.
#[test]
fn a_bias_brings_the_even_harmonics() {
    let n = RATE as usize / 5;
    let x = sine(1_000.0, 1.0, 2 * n, RATE);
    for curve in CURVES {
        for (bias, even) in [(0.0, false), (0.5, true)] {
            let y = &through(curve, &x, 3.0, bias)[n..];
            let h = harmonics(y, 1_000.0, RATE, 0, n, 4);
            println!("{curve:?}, bias {bias}: the second {:.1} dB, DC {:.4}", db(h[1].0), dc(y));
            assert_eq!(db(h[1].0) > -40.0, even, "{curve:?} {bias}: {h:?}");
            assert_eq!(dc(y).abs() > 1e-3, even, "{curve:?} {bias}: {}", dc(y));
            if !even {
                assert!(db(h[1].0) < -150.0 && db(dc(y).abs()) < -150.0, "{curve:?}: {h:?} {}", dc(y));
            }
        }
    }
}

/// What isn't a number is got over at once: this runs on JACK's thread.
#[test]
fn not_a_number_is_got_over() {
    for curve in CURVES {
        let mut f = Fold::new(curve);
        for (k, x) in noise(1_000, 1.0, 6).into_iter().enumerate() {
            let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY][k % 3];
            for (x, gain, bias) in [
                (x, 4.0, 0.2),
                (bad, 4.0, 0.2),
                (x, bad, 0.2),
                (x, 4.0, bad),
                (x, 1e300, 1e300),
                (x, 4.0, 0.2),
            ] {
                let y = f.run(x, gain, bias);
                assert!(y.abs() <= 2.0 + 1e-9, "{curve:?} {k}: {y}");
            }
        }
    }
}

/// For assay's engine.
struct Still([Fold; 2], f64);

impl Rig for Still {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = self.0[0].run(*v, self.1, 0.0));
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (f, x) in self.0.iter_mut().zip([l, r]) {
            x.iter_mut().for_each(|v| *v = f.run(*v, self.1, 0.0));
        }
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// The engine reads one figure, and agrees; and it says the bits are the same in any size of block.
#[test]
fn assays_engine_reads_what_folds_back_the_same() {
    let n = RATE as usize / 5;
    let hz = telling(4_000.0, n, RATE);
    for curve in CURVES {
        let text = format!(
            "schema = 1\nname = \"a fold\"\nrate = {RATE}\nceiling_dbfs = 0\n\
             [[check]]\nmeasure = \"aliasing\"\nat_hz = {hz}\nat_dbfs = 0\nbelow_hz = 20000\nexpect = {{ max = 0 }}\n\
             [[check]]\nmeasure = \"blocks\"\nexpect = {{ holds = true }}\n\
             [[check]]\nmeasure = \"deterministic\"\nexpect = {{ holds = true }}\n"
        );
        let make = || Still([Fold::new(curve); 2], 7.0);
        let report = analyze_probe::run(&Plan::from_toml(&text).unwrap(), make);
        report.must_pass();
        let engines = report.outcomes[0].value.expect("a number");
        let y = through(curve, &sine(hz, 1.0, 2 * n, RATE), 7.0, 0.0);
        let ours = db(worst_product_below(&y[n..], hz, RATE, 0, 20_000.0).0);
        println!("{curve:?}, {hz} Hz by 7: {engines:.2} dB by the engine, {ours:.2} here");
        assert!((engines - ours).abs() < 0.01, "{engines} {ours}");
    }
}

/// assay's `synth` pack on each curve, a full sine in and a gain of 3, held to arithmetic: the harmonics of the
/// folded sine are its Fourier series, worked out here from the curve itself, and the averaging takes each down
/// as a sample-long mean does, by `sinc(f / rate)`, before those over half the rate fold. That takes the sine
/// for straight between samples, so half a dB is allowed. Then broken on purpose: with nothing averaged, with DC and with a gain that steps by the block.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    use analyze_testkit::rigs::{Broken, Fault};
    const GAIN: f64 = 3.0;
    let (rate, hz) = (f64::from(RATE), 995.0);
    let plan = |curve: Curve| {
        // The `n`th harmonic, by a sum round the cycle, and what the averaging leaves of it.
        let of = |n: usize| {
            const N: usize = 1 << 16;
            let at = |k: usize| 2.0 * PI * (k as f64 + 0.5) / N as f64;
            let sum: f64 =
                (0..N).map(|k| plain(curve, GAIN * libm::sin(at(k))) * libm::sin(n as f64 * at(k))).sum();
            let x = PI * n as f64 * hz / rate;
            (2.0 * sum / N as f64 * libm::sin(x) / x).abs()
        };
        let first = of(1);
        // Those over half the rate that come down where they're heard: only odd ones, with no bias.
        let heard = |n: &usize| {
            let f = (*n as f64 * hz) % rate;
            f.min(rate - f) < 20_000.0
        };
        let folds = (49..400).step_by(2).filter(heard).map(of).fold(0.0, f64::max) / first;
        let own = libm::sqrt((3..49).step_by(2).map(|n| of(n).powi(2)).sum::<f64>()) / first;
        println!("{curve:?}: {:.2} dB, {:.1} folded, {:.2} THD", db(first), db(folds), db(own));
        let text = format!(
            "schema = 1\nname = \"{curve:?}\"\nrate = {RATE}\npack = \"synth\"\n[stated]\nhz = {hz}\n\
             level_dbfs = {}\naliasing_db = {}\nthd_db = {}\ndc_fs = 1e-6\n",
            db(first),
            db(folds).max(-200.0) + 0.5,
            db(own) + 0.1
        );
        Plan::from_toml(&text).unwrap()
    };
    for curve in CURVES {
        let report = analyze_probe::run(&plan(curve), || Still([Fold::new(curve); 2], GAIN));
        report.outcomes.iter().for_each(|o| println!("{curve:?}: {}", o.line()));
        report.must_pass();
    }
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("the broken ones skipped: slow, set FAMILY_SLOW=1 to run them");
        return;
    }
    struct Bare;
    impl Rig for Bare {
        fn process(&mut self, x: &mut [f64]) {
            x.iter_mut().for_each(|v| *v = plain(Curve::Tri, GAIN * *v));
        }
        fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
            self.process(l);
            self.process(r);
        }
        fn gr_db(&self) -> f64 {
            0.0
        }
    }
    let tri = plan(Curve::Tri);
    assert_eq!(analyze_probe::run(&tri.only("aliasing"), || Bare).not_passed(), ["aliasing"]);
    for (fault, by) in [(Fault::Dc, "dc"), (Fault::Zipper, "blocks")] {
        let make = || Broken::new(Still([Fold::new(Curve::Tri); 2], GAIN), fault);
        assert_eq!(analyze_probe::run(&tri.only(by), make).not_passed(), [by], "{fault:?}");
    }
}

/// What folds back below 20 kHz, dB under the loudest harmonic there is: a fold can leave its own
/// tone's fundamental as near nothing as it likes.
fn folded(y: &[f64], hz: f64) -> f64 {
    let s = spectrum(y);
    let first = s[(hz * y.len() as f64 / f64::from(RATE)).round() as usize];
    let loudest = s[1..].iter().fold(0.0f64, |a, v| a.max(*v));
    db(worst_product_below(y, hz, RATE, 0, 20_000.0).0 * first / loudest)
}

/// The header's table: the worst with the gain anywhere from 1 to 10. Each is held to what it was, within
/// 1 dB; under −200 it's only the reading's own floor.
#[test]
fn what_folds_back_is_the_headers() {
    let n = RATE as usize / 5;
    for (curve, was) in [
        (Curve::Tri, [[-67.5, -54.9], [-44.4, -32.0], [-34.7, -19.6]]),
        (Curve::Sine, [[-200.0, -200.0], [-200.0, -200.0], [-118.1, -100.0]]),
    ] {
        for (hz, was) in [250.0, 1_000.0, 4_000.0].into_iter().zip(was) {
            let hz = telling(hz, n, RATE);
            let x = sine(hz, 1.0, 2 * n, RATE);
            let mut worst = [(-400.0, 0.0); 2];
            for k in 0..=90 {
                let gain = 1.0 + 0.1 * f64::from(k);
                let bare: Vec<f64> = x[n..].iter().map(|x| plain(curve, gain * x)).collect();
                for (w, y) in worst.iter_mut().zip([&through(curve, &x, gain, 0.0)[n..], &bare]) {
                    let got = folded(y, hz);
                    *w = if got > w.0 { (got, gain) } else { *w };
                }
            }
            println!(
                "{curve:?} at {hz} Hz: {:.1} dB at a gain of {:.1}; not averaged, {:.1} at {:.1}",
                worst[0].0, worst[0].1, worst[1].0, worst[1].1
            );
            for ((got, _), was) in worst.into_iter().zip(was) {
                assert!(
                    (got.max(-200.0) - was).abs() < 1.0,
                    "{curve:?} at {hz}: {got}, the header has {was}"
                );
            }
        }
    }
}

/// What it costs, printed and never judged: `cargo test -p synth-fold cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: u32 = 200_000;
    let x = sine(1_000.0, 1.0, N as usize, RATE);
    for curve in CURVES {
        for (name, moving) in [("still", 0.0), ("moving", 1.0)] {
            let mut f = Fold::new(curve);
            let t = std::time::Instant::now();
            let sum: f64 = x
                .iter()
                .enumerate()
                .map(|(k, &x)| {
                    let m = moving * (k % 100) as f64 / 100.0;
                    f.run(std::hint::black_box(x), 4.0 + m, 0.2 + m)
                })
                .sum();
            std::hint::black_box(sum);
            let ns = t.elapsed().as_nanos() as f64 / f64::from(N);
            println!("{curve:?}, its gain and bias {name}: {ns:.1} ns a sample");
        }
    }
}
