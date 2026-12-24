//! The ring modulator's checks (`BRIEF-futz-modulation.md`, section 7), by hand until assay runs them
//! (step M7).

use super::*;
use crate::testing::{RATES, measured, rules, through, unit};
use analyze_testkit::measure::{rms, tone};
use analyze_testkit::signal::sine;
use analyze_testkit::{db, level};
use std::f64::consts::{PI, TAU};

rules!(
    Ring,
    {
        let d = Settings::default();
        vec![
            d,
            Settings { carrier: 1.0, ..d },
            Settings { carrier: 2_000.0, mix: 60.0, ..d },
            Settings { carrier: 333.3, mix: 50.0, ..d },
            Settings { mix: 0.0, ..d },
        ]
    },
    slow: [""],
    wave: "carrier",
    // Half and half is louder than either where the two fall in step.
    between: |id| if id == "mix" { &[50.0] } else { &[] },
    apart: 0.0
);

#[test]
fn as_a_recipe_has_them() {
    assert_eq!(Settings::default(), Settings { on: true, carrier: 30.0, mix: 100.0 });
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!((read("carrier", "1.5 kHz"), read("mix", "60 %")), (Ok(1500.0), Ok(60.0)));
}

/// Each half as loud as the tone, 6.02 dB down, and the tone itself gone.
#[test]
fn a_tone_becomes_two() {
    for rate in RATES {
        let n = rate as usize;
        let s = Settings { carrier: 100.0, ..Settings::default() };
        let y = &through::<Ring>(rate, &s, &sine(1000.0, level(-6.0), n, rate))[0];
        let [low, itself, high] = [900.0, 1000.0, 1100.0].map(|hz| db(tone(y, hz, rate, 0, n).0));
        println!("{rate}: {low:.4} and {high:.4} dBFS, the tone {itself:.0}");
        for side in [low, high] {
            assert!((side + 12.04).abs() < 0.03 && (side + 6.0 + 6.0206).abs() < 0.01, "{rate}: {side}");
        }
        assert!(itself <= -140.0, "{rate}: {itself}");
        let checks = "
            [[check]]
            measure = \"product\"
            expect = { curve = [[900, -6.02], [1100, -6.02]], tol = 0.01 }
            [[check]]
            measure = \"product\"
            at_hz = 1000
            expect = { max = -120 }";
        measured(rate, "ring", checks, || unit::<Ring>(rate, &s));
    }
}

/// A steady 1 comes out as the carrier: how far its phase slips in nine seconds.
#[test]
fn the_carrier_keeps_its_pitch() {
    for rate in RATES {
        for hz in [1.0, 30.0, 440.0, 1999.0] {
            let n = rate as usize;
            let y =
                &through::<Ring>(rate, &Settings { carrier: hz, ..Settings::default() }, &vec![1.0; 10 * n])
                    [0];
            let slip = tone(y, hz, rate, 9 * n, n).1 - tone(y, hz, rate, 0, n).1;
            let off = ((slip + PI).rem_euclid(TAU) - PI) / (TAU * 9.0);
            assert!(off.abs() < 1e-6 * hz, "{rate}, {hz}: {off} Hz out");
        }
    }
}

/// What the mix brings back is the tone, at its share.
#[test]
fn the_mix_brings_the_tone_back() {
    let (rate, n) = (48_000, 48_000);
    let x = sine(1000.0, 0.5, n, rate);
    for (mix, dry) in [(0.0, 1.0f64), (25.0, 0.75), (50.0, 0.5), (75.0, 0.25)] {
        let y = &through::<Ring>(rate, &Settings { carrier: 100.0, mix, ..Settings::default() }, &x)[0];
        assert!((tone(y, 1000.0, rate, 0, n).0 / 0.5 - dry.sqrt()).abs() < 1e-9, "{mix}");
        // Ringing is 3 dB under the sound, its powers being half of it.
        let power = (rms(y) / rms(&x)).powi(2);
        assert!((power - (dry + 0.5 * (1.0 - dry))).abs() < 1e-9, "{mix}: {power}");
    }
}

/// Worked at the rate, so a line past half of it folds, as loud as it was: declared, not prevented.
#[test]
fn past_half_the_rate_it_folds() {
    let (rate, n) = (48_000, 48_000);
    let s = Settings { carrier: 2_000.0, ..Settings::default() };
    // 24.5 kHz comes back as 23.5.
    let y = &through::<Ring>(rate, &s, &sine(22_500.0, 0.5, n, rate))[0];
    assert!((tone(y, 23_500.0, rate, 0, n).0 - 0.25).abs() < 1e-9);
    assert_eq!(unit::<Ring>(rate, &s).facts().aliasing, Aliasing::Effect);
}
