//! The flanger's checks (`BRIEF-futz-modulation.md`, section 7), by hand until assay runs them (step M7).

use super::*;
use crate::testing::{RATES, deepest, ends, lowest_notch, measured, rules, through, unit};
use analyze_testkit::db;
use analyze_testkit::measure::{modulation, response, spectrum};
use analyze_testkit::signal::{impulse, sine};

rules!(
    Flanger,
    {
        let d = Settings::default();
        vec![
            d,
            Settings { rate: 5.0, delay: 0.01, sweep: 100.0, feedback: 95.0, ..d },
            Settings { rate: 5.0, delay: 0.000_1, sweep: 100.0, feedback: -95.0, mix: 100.0, ..d },
            Settings { delay: 0.003, sweep: 0.0, feedback: 0.0, ..d },
            Settings { feedback: -50.0, mix: 30.0, ..d },
            Settings { mix: 0.0, ..d },
        ]
    },
    slow: ["delay", "sweep"],
    wave: "rate",
    between: |_| &[],
    apart: 1e-12
);

#[test]
fn as_a_recipe_has_them() {
    let d = Settings { on: true, rate: 0.2, delay: 0.001, sweep: 80.0, feedback: 50.0, mix: 50.0 };
    assert_eq!(Settings::default(), d);
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!((read("delay", "1 ms"), read("sweep", "80 %")), (Ok(0.001), Ok(80.0)));
    assert_eq!(read("feedback", "-50 %"), Ok(-50.0));
    assert!(read("feedback", "100 %").is_err() && read("delay", "0 ms").is_err());
}

/// What a click comes out as, with the sweep held still.
fn held(rate: u32, delay: f64, feedback: f64, mix: f64, secs: usize) -> Vec<f64> {
    let s = Settings { delay, sweep: 0.0, feedback, mix, ..Settings::default() };
    let mut h = impulse(secs * rate as usize, 0, 1.0);
    unit::<Flanger>(rate, &s).process(&mut h);
    h
}

/// At `(2k + 1) / 2τ`, and how deep: all the way at a whole number of samples, and as far as the read lets it
/// between them.
#[test]
fn the_notches_are_where_the_comb_has_them() {
    for (rate, delay, least) in [
        (48_000, 0.001, 60.0),
        (96_000, 0.001, 60.0),
        (44_100, 0.001, 30.0),
        (48_000, 48.5 / 48_000.0, 30.0),
        (48_000, 2.5 / 48_000.0 + 0.0002, 30.0),
    ] {
        let h = held(rate, delay, 0.0, 50.0, 1);
        let gain = |hz: f64| response(&h, hz, rate).gain;
        for k in 0.. {
            let want = (2.0 * f64::from(k) + 1.0) / (2.0 * delay);
            if want > 0.4 * f64::from(rate) {
                break;
            }
            let at = deepest(gain, want - 0.3 / delay, want + 0.3 / delay);
            let depth = -db(gain(at));
            println!("{rate}, {:.4} ms: a notch at {at:.1} Hz, {depth:.1} dB", 1000.0 * delay);
            if want < 5_000.0 {
                assert!((at / want - 1.0).abs() < 0.01, "{rate}, {delay}: {at}, not {want}");
                assert!(depth >= least, "{rate}, {delay}: {depth} dB at {at}");
            }
        }
    }
}

#[test]
fn assay_counts_them() {
    for rate in RATES {
        // 500 Hz and every 1,000 on, to 0.45 of the rate.
        let count = (0.45 * f64::from(rate) / 1000.0 + 0.5).floor();
        if rate == 44_100 {
            continue; // Between samples, its top ones aren't 10 dB deep.
        }
        let checks = format!("[[check]]\nmeasure = \"notches\"\nexpect = {{ value = {count}, tol = 0 }}");
        let s = Settings { sweep: 0.0, feedback: 0.0, ..Settings::default() };
        measured(rate, "flanger", &checks, || unit::<Flanger>(rate, &s));
    }
}

/// `½ + ½/(1 − g)` at `k / τ`; below 0, that between them.
#[test]
fn feedback_lifts_the_peaks() {
    for rate in [48_000, 96_000] {
        for (g, want) in [(50.0, 3.5218), (-50.0, 3.5218), (95.0, 20.4238), (0.0, 0.0)] {
            let h = held(rate, 0.001, g, if g < 0.0 { 100.0 } else { 50.0 }, 2);
            for hz in [1000.0, 2000.0, 3000.0] {
                if g < 0.0 {
                    // The copy alone, between them: 1/(1 − |g|).
                    let got = db(response(&h, hz + 500.0, rate).gain);
                    assert!((got - db(2.0)).abs() < 0.05, "{rate}, {g}: {got}");
                } else {
                    let got = db(response(&h, hz, rate).gain);
                    assert!((got - want).abs() < 0.05, "{rate}, {g}, {hz}: {got}, not {want}");
                }
            }
        }
    }
}

/// Under −60 dB of a click's first coming back by the time `gᵏ` says.
#[test]
fn it_always_dies_away() {
    for rate in RATES {
        for g in [95.0, -95.0, 50.0, -20.0] {
            for delay in [0.001, 0.01] {
                let h = held(rate, delay, g, 100.0, 4);
                let late = delay * f64::from(rate);
                let rounds = libm::ceil(libm::log(1e-3) / libm::log((g / 100.0f64).abs()));
                let over = libm::ceil((rounds + 1.0) * late) as usize + 2;
                let left = h[over..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
                assert!(left <= 1e-3, "{rate}, {g}, {delay}: {left} after {over}");
            }
        }
    }
}

/// How often and how far it sweeps, by its lowest notch: `1 / 2τ`.
#[test]
fn it_sweeps_as_the_dials_say() {
    for (rate, hz, sweep) in
        [(44_100, 1.0, 80.0), (48_000, 1.0, 80.0), (96_000, 1.0, 80.0), (48_000, 0.5, 50.0)]
    {
        let s = Settings { rate: hz, sweep, feedback: 0.0, ..Settings::default() };
        let notch = lowest_notch(&mut unit::<Flanger>(rate, &s), rate, 4, 150.0);
        let ms: Vec<f64> = notch.iter().map(|hz| 500.0 / hz).collect();
        let (lo, hi) = ends(&ms);
        let found = modulation(&ms, 100.0).unwrap().rate;
        println!("{rate}, {hz} Hz, {sweep} %: {lo:.4} to {hi:.4} ms, {found:.4} Hz");
        assert!((lo / (1.0 - sweep / 100.0) - 1.0).abs() < 0.02, "{rate}: down to {lo}");
        assert!((hi / (1.0 + sweep / 100.0) - 1.0).abs() < 0.02, "{rate}: up to {hi}");
        assert!((found / hz - 1.0).abs() < 0.02, "{rate}: {found} Hz");
    }
}

/// All the way down, it stops at two samples: it never reaches the sound itself.
#[test]
fn it_never_goes_through_zero() {
    for rate in RATES {
        for delay in [0.000_1, 0.01] {
            let s = Settings { delay, sweep: 100.0, rate: 5.0, ..Settings::default() };
            let mut u = unit::<Flanger>(rate, &s);
            let mut least = f64::MAX;
            for _ in 0..rate / 4 {
                u.process(&mut [0.1]);
                least = least.min(u.readouts().delay_ms * f64::from(rate) / 1000.0);
            }
            assert!((least - LEAST).abs() < 0.01, "{rate}, {delay}: {least} samples");
        }
    }
}

/// What a read that moves leaves beside a tone: each `most` is 3 dB over what was measured (2026-12-24).
#[test]
fn what_the_moving_read_adds() {
    for (rate, hz, most) in [
        (44_100, 1_000, -126.4),
        (48_000, 1_000, -128.2),
        (96_000, 1_000, -154.5),
        (48_000, 5_000, -73.2),
        (48_000, 10_000, -49.8),
    ] {
        // Once a second, so a second is one sweep and a whole number of the tone.
        let n = rate as usize;
        let s = Settings { rate: 1.0, feedback: 0.0, mix: 100.0, ..Settings::default() };
        let y = through::<Flanger>(rate, &s, &sine(f64::from(hz), 0.5, 2 * n, rate))[0].split_off(n);
        let own = 2 * (f64::from(hz) * std::f64::consts::TAU * 0.0008) as usize + 40;
        let lines = spectrum(&y);
        let beside = lines.iter().enumerate().filter(|(k, _)| k.abs_diff(hz as usize) > own);
        let (at, worst) = beside.fold((0, 0.0f64), |(i, m), (k, v)| if *v > m { (k, *v) } else { (i, m) });
        let worst = db(worst / 0.5);
        println!("{rate}, {hz} Hz: {worst:.1} dB against the tone, at {at} Hz");
        assert!(worst < most, "{rate}, {hz}: {worst}");
    }
}
