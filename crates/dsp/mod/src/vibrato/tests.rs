//! The vibrato's checks (`BRIEF-futz-modulation.md`, section 7), by hand until assay runs them (step M7).

use super::*;
use crate::testing::{RATES, measured, rules, through, unit};
use analyze_testkit::db;
use analyze_testkit::measure::{self, spectrum};
use analyze_testkit::signal::sine;

rules!(
    Vibrato,
    {
        let d = Settings::default();
        vec![
            d,
            Settings { shape: Shape::Triangle, ..d },
            Settings { rate: 0.5, depth: 100.0, ..d },
            Settings { rate: 0.5, depth: 100.0, shape: Shape::Triangle, ..d },
            Settings { rate: 12.0, depth: 0.0, ..d },
            Settings { rate: 12.0, depth: 61.0, ..d },
        ]
    },
    slow: ["rate", "depth"],
    wave: "rate",
    between: |_| &[]
);

#[test]
fn as_a_recipe_has_them() {
    let s = Settings::default();
    assert_eq!(s, Settings { on: true, rate: 5.5, depth: 30.0, shape: Shape::Sine });
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!((read("depth", "30 cents"), read("rate", "5.5 Hz")), (Ok(30.0), Ok(5.5)));
    assert_eq!(read("depth", "0.5 semitones"), Ok(50.0));
    assert_eq!(read("shape", "triangle"), Ok(1.0));
    assert!(read("depth", "101 cents").is_err() && read("shape", "square").is_err());
    assert_eq!(Settings { shape: Shape::Square, ..s }.held().shape, Shape::Sine);
}

/// The pitch of a tone through it once it's settled, cents, a thousand readings a second or so, and how many.
fn pitch(rate: u32, u: &mut Vibrato, secs: usize) -> (Vec<f64>, f64) {
    let (hz, lead) = (f64::from(rate) / 48.0, rate as usize / 2);
    let mut y = sine(hz, 0.5, lead + secs * rate as usize, rate);
    u.process(&mut y);
    (measure::cents(&measure::track(&y[lead..], hz, rate, 48), hz, rate, 48), hz)
}

fn ends(x: &[f64]) -> (f64, f64) {
    x.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
}

/// Up by the dial, and down by `1200·log2(1 − r)`: 30.53 at 30.
#[test]
fn the_pitch_goes_as_far_as_the_dial_says() {
    assert!((1200.0 * libm::log2(1.0 - ratio(30.0)) + 30.53).abs() < 0.005);
    let d = Settings::default();
    for (rate, s) in [
        (44_100, d),
        (48_000, d),
        (96_000, d),
        (48_000, Settings { shape: Shape::Triangle, ..d }),
        (48_000, Settings { rate: 1.0, depth: 100.0, ..d }),
        (48_000, Settings { rate: 1.0, depth: 100.0, shape: Shape::Triangle, ..d }),
        (48_000, Settings { rate: 7.0, depth: 10.0, ..d }),
    ] {
        let (cents, per_sec) = pitch(rate, &mut unit(rate, &s), 4);
        let (down, up) = ends(&cents);
        let want = 1200.0 * libm::log2(1.0 - ratio(s.depth));
        let found = measure::modulation(&cents, per_sec).unwrap().rate;
        println!("{rate}, {s:?}: {up:+.2} and {down:+.2} cents, {found:.4} Hz");
        assert!((up / s.depth - 1.0).abs() < 0.02, "{rate}, {s:?}: up {up}");
        assert!((down / want - 1.0).abs() < 0.02, "{rate}, {s:?}: down {down}, not {want}");
        assert!((found / s.rate - 1.0).abs() < 0.01, "{rate}, {s:?}: {found} Hz");
    }
}

#[test]
fn assay_reads_the_same() {
    for rate in RATES {
        let checks = "
            [[check]]
            measure = \"vibrato_rate\"
            expect = { value = 5.5, tol_pct = 1 }
            [[check]]
            measure = \"vibrato_depth\"
            expect = { value = 60.53, tol_pct = 2 }";
        measured(rate, "vibrato", checks, || Vibrato::new(f64::from(rate)));
    }
}

/// A sine is most of the time on its way, a triangle at one pitch or the other.
#[test]
fn a_triangle_is_two_pitches_by_turns() {
    let at_an_end = |shape| {
        let (cents, _) = pitch(48_000, &mut unit(48_000, &Settings { shape, ..Settings::default() }), 4);
        let (lo, hi) = ends(&cents);
        let near = cents.iter().filter(|c| (**c - lo).min(hi - **c) < 1.0).count();
        near as f64 / cents.len() as f64
    };
    let (sine, triangle) = (at_an_end(Shape::Sine), at_an_end(Shape::Triangle));
    println!("within a cent of an end: a sine {sine:.2} of the time, a triangle {triangle:.2}");
    assert!(sine < 0.3 && triangle > 0.9);
}

/// Fed a ramp, a line gives back the ramp as it was that long ago: over whole cycles, that's its latency.
#[test]
fn it_is_as_late_as_it_says() {
    let d = Settings::default();
    for rate in RATES {
        for s in [
            Settings { rate: 5.0, ..d },
            Settings { rate: 0.5, depth: 100.0, ..d },
            Settings { rate: 0.5, depth: 100.0, shape: Shape::Triangle, ..d },
            Settings { rate: 12.0, depth: 0.0, ..d },
        ] {
            let mut u = unit::<Vibrato>(rate, &s);
            let (lead, n) = (rate as usize, 2 * rate as usize);
            let mut y: Vec<f64> = (0..lead + n).map(|k| k as f64).collect();
            u.process(&mut y);
            let late = y[lead..].iter().zip(lead..).map(|(v, k)| k as f64 - v).sum::<f64>() / n as f64;
            let says = u.facts().latency;
            println!(
                "{rate}, {} Hz, {} cents, {:?}: {late:.3} samples late, says {says}",
                s.rate, s.depth, s.shape
            );
            assert!((late - says as f64).abs() < 0.51, "{rate}, {s:?}: {late}, not {says}");
        }
    }
}

/// The rate from one end to the other at once, at the deepest: over the half second it takes, the pitch goes past
/// the depth by what the delay moving to its new sweep adds. In octaves, and not by the period, the last was 544. `most` is 10% over what was measured (2026-12-24).
#[test]
fn a_new_rate_doesnt_lurch() {
    for (depth, from, to, most) in
        [(30.0, 0.5, 12.0, 59.0), (100.0, 0.5, 12.0, 194.0), (100.0, 12.0, 0.5, 215.0)]
    {
        let rate = 48_000;
        let mut furthest = 0.0f64;
        for seed in 0..8 {
            let s = Settings { rate: from, depth, ..Settings::default() };
            let mut u = unit::<Vibrato>(rate, &s);
            u.seed(seed);
            u.process(&mut vec![0.0; 4_800]);
            u.set(&Settings { rate: to, ..s });
            let x = sine(1000.0, 0.5, 48_000, rate);
            let mut y = x.clone();
            u.process(&mut y);
            let track = measure::track(&y[4_800..], 1000.0, rate, 48);
            let (lo, hi) = ends(&measure::cents(&track, 1000.0, rate, 48));
            furthest = furthest.max(hi).max(-lo);
        }
        println!("{depth} cents, {from} to {to} Hz: {furthest:.0} cents at the furthest");
        assert!(furthest < most, "{depth}, {from} to {to}: {furthest}");
    }
}

/// What a read that moves leaves beside a tone: each `most` is 3 dB over what was measured (2026-12-24).
#[test]
fn what_the_moving_read_adds() {
    for (rate, hz, most) in [
        (44_100, 1_000, -124.7),
        (48_000, 1_000, -128.3),
        (96_000, 1_000, -153.0),
        (48_000, 5_000, -72.4),
        (48_000, 10_000, -48.2),
    ] {
        let n = rate as usize;
        let s = Settings { rate: 5.0, ..Settings::default() };
        let y = through::<Vibrato>(rate, &s, &sine(f64::from(hz), 0.5, 2 * n, rate))[0].split_off(n);
        // The sweep's own lines, five hertz apart: as many as it turns the phase by, and some.
        let turns = f64::from(hz) / 5.0 * ratio(30.0);
        let own = 5 * (turns as usize + 15);
        let lines = spectrum(&y);
        let beside = lines.iter().enumerate().filter(|(k, _)| k.abs_diff(hz as usize) > own);
        let (at, worst) = beside.fold((0, 0.0f64), |(i, m), (k, v)| if *v > m { (k, *v) } else { (i, m) });
        let worst = db(worst / 0.5);
        println!("{rate}, {hz} Hz: {worst:.1} dB against the tone, at {at} Hz");
        assert!(worst < most, "{rate}, {hz}: {worst}");
    }
}
