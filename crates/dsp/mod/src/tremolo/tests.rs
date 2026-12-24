//! The tremolo's checks (`BRIEF-futz-modulation.md`, section 7), by hand until assay runs them (step M7).

use super::*;
use crate::testing::{RATES, measured, rules, through, unit};
use analyze_testkit::db;
use analyze_testkit::rigs::loudest_above;
use analyze_testkit::signal::sine;

rules!(
    Tremolo,
    {
        let d = Settings::default();
        vec![
            d,
            Settings { shape: Shape::Triangle, depth: 100.0, ..d },
            Settings { shape: Shape::Square, rate: 20.0, depth: 100.0, ..d },
            Settings { lead: 180.0, ..d },
            Settings { shape: Shape::Square, rate: 0.5, lead: 77.0, ..d },
            Settings { depth: 0.0, ..d },
        ]
    },
    slow: [""],
    wave: "rate",
    between: |_| &[],
    apart: 0.0
);

#[test]
fn as_a_recipe_has_them() {
    let d = Settings { on: true, rate: 5.0, depth: 50.0, shape: Shape::Sine, lead: 0.0 };
    assert_eq!(Settings::default(), d);
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!((read("depth", "50 %"), read("lead", "90 degrees")), (Ok(50.0), Ok(90.0)));
    assert_eq!((read("rate", "120 bpm"), read("shape", "square")), (Ok(2.0), Ok(2.0)));
}

/// The gain each side was given over `secs`: what comes of a steady 1.
fn gains(rate: u32, s: &Settings, secs: usize) -> [Vec<f64>; 2] {
    through::<Tremolo>(rate, s, &vec![1.0; secs * rate as usize])
}

/// From 1 to `1 − D`: −6.02 dB at 50%.
#[test]
fn it_goes_from_full_to_the_depth() {
    for rate in RATES {
        for shape in SHAPES {
            for depth in [0.0, 25.0, 50.0, 100.0] {
                let s = Settings { shape, depth, ..Settings::default() };
                let [g, _] = gains(rate, &s, 2);
                let (lo, hi) = g.iter().fold((f64::MAX, 0.0f64), |(lo, hi), g| (lo.min(*g), hi.max(*g)));
                let d = depth / 100.0;
                assert!((lo - (1.0 - d)).abs() <= 0.001 * d, "{rate}, {shape:?}, {depth}: down to {lo}");
                assert!(hi <= 1.0 && db(hi) > -0.01, "{rate}, {shape:?}, {depth}: up to {hi}");
            }
        }
    }
}

#[test]
fn assay_reads_its_rate_and_depth() {
    for rate in RATES {
        for (hz, shape) in [(5.0, Shape::Sine), (2.0, Shape::Triangle), (5.0, Shape::Square)] {
            let checks = format!(
                "[[check]]
                measure = \"tremolo_rate\"
                expect = {{ value = {hz}, tol_pct = 1 }}
                [[check]]
                measure = \"tremolo_depth\"
                expect = {{ value = 6.0206, tol_pct = 2 }}"
            );
            let s = Settings { rate: hz, shape, ..Settings::default() };
            measured(rate, &format!("tremolo, {shape:?}"), &checks, || unit::<Tremolo>(rate, &s));
        }
    }
}

/// A square at its fastest, all the way down, on 200 Hz at full scale: its edges put nothing above 4 kHz.
#[test]
fn a_squares_edges_dont_click() {
    for rate in RATES {
        let x = sine(200.0, 1.0, 2 * rate as usize, rate);
        for depth in [50.0, 100.0] {
            let s = Settings { shape: Shape::Square, rate: 20.0, depth, ..Settings::default() };
            let burst = loudest_above(&through::<Tremolo>(rate, &s, &x)[0], 0, rate, 4000.0);
            println!("{rate}, a square at 20 Hz, {depth} %: {burst:.1} dBFS above 4 kHz");
            assert!(burst < -80.0, "{rate}, {depth}: {burst}");
        }
    }
}

/// The right is the left as it will be, a quarter of a cycle on; and half a cycle on, one's down as far as the
/// other's up.
#[test]
fn the_right_leads() {
    let d = Settings::default();
    for shape in SHAPES {
        let [l, r] = gains(48_000, &Settings { shape, lead: 90.0, ..d }, 1);
        let quarter = 48_000 / 5 / 4;
        for n in 0..l.len() - quarter {
            assert!((r[n] - l[n + quarter]).abs() < 1e-9, "{shape:?}, {n}");
        }
        let [l, r] = gains(48_000, &Settings { shape, lead: 180.0, ..d }, 1);
        assert!(l.iter().zip(&r).all(|(l, r)| (l + r - 1.5).abs() < 1e-9), "{shape:?}");
        let [l, r] = gains(48_000, &Settings { shape, ..d }, 1);
        assert_eq!(l, r);
    }
}

#[test]
fn a_lead_takes_two_channels() {
    let of = |lead| unit::<Tremolo>(48_000, &Settings { lead, ..Settings::default() }).facts().channels;
    assert_eq!((of(0.0), of(90.0)), (Channels::Either, Channels::Two));
}
