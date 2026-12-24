//! The phaser's checks (`BRIEF-futz-modulation.md`, section 7), that no spec in `specs/` can read.

use super::*;
use crate::testing::{RATES, deepest, ends, lowest_notch, rules, unit, voice};
use analyze_testkit::db;
use analyze_testkit::measure::{modulation, response};
use analyze_testkit::signal::impulse;
use std::f64::consts::PI;

rules!(
    Phaser,
    {
        let d = Settings::default();
        vec![
            d,
            Settings { stages: 12, feedback: 90.0, ..d },
            Settings { stages: 12, feedback: 90.0, low: 50.0, high: 10_000.0, rate: 5.0, ..d },
            Settings { stages: 2, low: 10_000.0, high: 50.0, mix: 100.0, ..d },
            Settings { stages: 8, low: 1_000.0, high: 1_000.0, feedback: 50.0, ..d },
            Settings { mix: 0.0, ..d },
        ]
    },
    slow: [""],
    wave: "rate",
    between: |_| &[],
    apart: 1e-12
);

#[test]
fn as_a_recipe_has_them() {
    let d = Settings { on: true, stages: 4, rate: 0.3, low: 200.0, high: 2_000.0, feedback: 0.0, mix: 50.0 };
    assert_eq!(Settings::default(), d);
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!((read("stages", "8"), read("high", "2 kHz")), (Ok(3.0), Ok(2_000.0)));
    assert!(read("stages", "3").is_err() && read("feedback", "91 %").is_err());
    let mut s = d;
    assert!(s.set_by_id("stages", 3.0));
    assert_eq!(s.stages, 8);
}

/// Where a row of `n` turning at `corner` has turned by `halves` half cycles.
fn turned(rate: u32, n: usize, corner: f64, halves: usize) -> f64 {
    let rate = f64::from(rate);
    let t = libm::tan(PI * corner / rate) * libm::tan(halves as f64 * PI / (2 * n) as f64);
    rate / PI * libm::atan(t)
}

/// What a click comes out as, with the corner held at 1 kHz.
fn held(rate: u32, stages: usize, feedback: f64) -> Vec<f64> {
    let s = Settings { stages, low: 1_000.0, high: 1_000.0, feedback, ..Settings::default() };
    let mut h = impulse(rate as usize, 0, 1.0);
    unit::<Phaser>(rate, &s).process(&mut h);
    h
}

#[test]
fn the_notches_are_where_the_formula_has_them() {
    // The brief's own figures, worked out apart from this.
    for (n, want) in [(4, &[414.7, 2_397.8][..]), (8, &[199.2, 668.7, 1_494.0, 4_863.3])] {
        for (k, want) in want.iter().enumerate() {
            assert!((turned(48_000, n, 1_000.0, 2 * k + 1) - want).abs() < 0.06, "{n}, {want}");
        }
    }
    std::thread::scope(|scope| {
        for rate in RATES {
            scope.spawn(move || each_count(rate));
        }
    });
}

fn each_count(rate: u32) {
    for n in [2, 4, 6, 8, 10, 12] {
        let h = held(rate, n, 0.0);
        let gain = |hz: f64| response(&h, hz, rate).gain;
        for k in 0..n / 2 {
            let want = turned(rate, n, 1_000.0, 2 * k + 1);
            let (lo, hi) = (turned(rate, n, 1_000.0, 2 * k), turned(rate, n, 1_000.0, 2 * k + 2));
            let at = deepest(gain, lo, hi.min(0.499 * f64::from(rate)));
            let depth = -db(gain(at));
            if rate == 48_000 {
                println!("{n} stages: a notch at {at:.1} Hz, {depth:.0} dB");
            }
            assert!((at / want - 1.0).abs() < 0.01, "{rate}, {n}: {at}, not {want}");
            assert!(depth >= 40.0, "{rate}, {n}: {depth} dB at {at}");
        }
    }
}

/// `½ + ½/(1 − g)` wherever the row's turned by whole cycles, the bottom among them, at any rate.
#[test]
fn feedback_lifts_the_peaks() {
    for rate in RATES {
        for n in [2, 4, 12] {
            for g in [50.0, 90.0] {
                let h = held(rate, n, g);
                let want = db(0.5 + 0.5 / (1.0 - g / 100.0));
                for k in 0..n / 2 {
                    let hz = turned(rate, n, 1_000.0, 2 * k);
                    let got = db(response(&h, hz, rate).gain);
                    assert!((got - want).abs() < 0.01, "{rate}, {n}, {g}, {hz}: {got}, not {want}");
                }
            }
        }
    }
}

/// How often and how far it sweeps, by its lowest notch, which goes with the corner through the formula.
#[test]
fn it_sweeps_as_the_dials_say() {
    for (rate, hz, low, high) in [
        (44_100, 0.5, 400.0, 2_000.0),
        (48_000, 0.5, 400.0, 2_000.0),
        (96_000, 0.5, 400.0, 2_000.0),
        (48_000, 1.0, 3_000.0, 1_000.0),
    ] {
        let s = Settings { rate: hz, low, high, ..Settings::default() };
        let notch = lowest_notch(&mut unit::<Phaser>(rate, &s), rate, 4, 100.0);
        let (lo, hi) = ends(&notch);
        let octaves: Vec<f64> = notch.iter().map(|hz| hz.log2()).collect();
        let found = modulation(&octaves, 100.0).unwrap().rate;
        let (bottom, top) = (turned(rate, 4, low.min(high), 1), turned(rate, 4, low.max(high), 1));
        println!(
            "{rate}, {hz} Hz: {lo:.1} to {hi:.1} Hz, by the formula {bottom:.1} to {top:.1}; {found:.4} Hz"
        );
        assert!((lo / bottom - 1.0).abs() < 0.02, "{rate}: down to {lo}, not {bottom}");
        assert!((hi / top - 1.0).abs() < 0.02, "{rate}: up to {hi}, not {top}");
        assert!((found / hz - 1.0).abs() < 0.02, "{rate}: {found} Hz");
    }
}

/// What twelve stages cost a sample, and four: recorded, not pinned. `cargo test --release` for the figure.
#[test]
fn what_it_costs() {
    let rate = 48_000;
    let x = voice(rate, 2.0);
    for (stages, feedback) in [(4, 0.0), (12, 0.0), (12, 90.0)] {
        let mut u = unit::<Phaser>(rate, &Settings { stages, feedback, ..Settings::default() });
        let ns = (0..5).map(|_| {
            let (mut l, mut r) = (x.clone(), x.clone());
            let start = std::time::Instant::now();
            u.process2(&mut l, &mut r);
            start.elapsed().as_nanos() as f64 / x.len() as f64
        });
        println!("{stages} stages, {feedback} %: {:.0} ns a sample, both sides", ns.fold(f64::MAX, f64::min));
    }
}

/// What it says it remembers is enough (`its_facts_hold`), and not many times more, which a part of a file
/// would be run for nothing.
#[test]
fn it_says_little_more_than_it_remembers() {
    let d = Settings::default();
    for (s, most) in [
        (d, 2.0),
        (Settings { stages: 12, ..d }, 2.0),
        (Settings { feedback: 50.0, ..d }, 2.0),
        (Settings { stages: 12, feedback: 90.0, low: 50.0, ..d }, 2.0),
        (Settings { stages: 2, feedback: 90.0, low: 50.0, ..d }, 2.0),
    ] {
        let s = Settings { high: s.low, mix: 100.0, ..s };
        let Memory::Short(says) = unit::<Phaser>(48_000, &s).facts().memory else { panic!() };
        // What's left of the sum of all its answer, `n` samples on, is the most it can give back then.
        let mut h = impulse(2 * says, 0, 1.0);
        unit::<Phaser>(48_000, &s).process(&mut h);
        let mut left = 0.0;
        let under = h.iter().rposition(|v| {
            left += v.abs();
            left > libm::pow(10.0, MEMORY_DB / 20.0)
        });
        let over = says as f64 / (under.unwrap() + 1) as f64;
        println!(
            "facts {} stages, {} %, {} Hz: says {says}, {over:.2} times what it does",
            s.stages, s.feedback, s.low
        );
        assert!((1.0..most).contains(&over), "{s:?}: {over}");
    }
}

/// A row a stage longer than it says, or shorter; and a corner that isn't where it says.
#[test]
fn a_stage_or_a_corner_out_is_found() {
    let (plan, s) = crate::specs::spec!(phaser, "phaser-4");
    for (n, corner) in [(3, 1_000.0), (5, 1_000.0), (4, 1_020.0)] {
        let off = || {
            let mut u = unit::<Phaser>(plan.rate, &Settings { low: corner, high: corner, ..s });
            (u.stages, u.n) = (Fade::new(n, samples(FADE_S, u.rate)), n);
            u
        };
        crate::specs::fails(&analyze_probe::run(&plan, off), "response");
    }
}
