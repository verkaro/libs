//! The rounding alone (`BRIEF-futz-crush.md`, section 7): its levels, its oddness, the laws and
//! their inverses, and the error's level against the textbook formulas. Tones are 997 Hz for one
//! second at 48 kHz: whole periods, and no sample's value come round twice.

use analyze_testkit::measure::{peak, tone};
use analyze_testkit::signal::{noise, sine};

use super::*;

const RATE: u32 = 48_000;
const HZ: f64 = 997.0;
const LAWS: [Law; 3] = [Law::Linear, Law::Mu, Law::A];

/// The brief's "−6 dBFS": a peak of a half. To the hundredth of a dB it matters, at 6 bits: from
/// −7 to −5 dBFS the error moves from 0.40 dB under its formula to 0.49 over.
fn half() -> Vec<f64> {
    sine(HZ, 0.5, RATE as usize, RATE)
}

fn at(dbfs: f64) -> Vec<f64> {
    sine(HZ, libm::pow(10.0, dbfs / 20.0), RATE as usize, RATE)
}

fn crushed(law: Law, bits: u32, x: &[f64], seed: Option<u64>) -> Vec<f64> {
    let dithered = |k: usize| seed.map_or(0.0, |s| dither(s, 0, k as u64));
    x.iter().enumerate().map(|(k, v)| quantize(law, bits, *v, dithered(k))).collect()
}

/// A level in dB, sine-referenced (`specs/shared.md`).
fn level(x: impl Iterator<Item = f64>, n: usize) -> f64 {
    10.0 * libm::log10(2.0 * x.map(|v| v * v).sum::<f64>() / n as f64)
}

/// The error's level: what comes out less what went in.
fn error(law: Law, bits: u32, x: &[f64], seed: Option<u64>) -> f64 {
    level(crushed(law, bits, x, seed).iter().zip(x).map(|(y, x)| y - x), x.len())
}

/// Every value of a sweep past full scale both ways, and the tiny ones.
fn inputs() -> Vec<f64> {
    let mut v: Vec<f64> = (0..=12_000).map(|i| f64::from(i) * 1e-4).collect();
    v.extend((1..300).map(|e| libm::pow(10.0, -f64::from(e))));
    v.extend(noise(20_000, 1.0, 5));
    v
}

#[test]
fn every_level_is_a_whole_number_of_steps() {
    for bits in 1..=MAX_BITS {
        let q = libm::pow(2.0, 1.0 - f64::from(bits));
        for (i, x) in inputs().into_iter().enumerate() {
            for d in [0.0, dither(3, 0, i as u64)] {
                let k = quantize(Law::Linear, bits, x, d) / q;
                assert!(k == libm::round(k) && k.abs() <= steps(bits), "{bits} bits, {x}: {k}");
            }
            // Undithered, the nearest.
            let off = quantize(Law::Linear, bits, x, 0.0) - x.clamp(-1.0, 1.0);
            assert!(off.abs() <= q / 2.0, "{bits} bits, {x}: {off}");
        }
    }
}

#[test]
fn one_bit_is_three_levels_and_a_half_goes_away_from_zero() {
    for (x, want) in [(-2.0, -1.0), (-0.5, -1.0), (0.0, 0.0), (0.499, 0.0), (0.5, 1.0), (1.0, 1.0)] {
        assert_eq!(quantize(Law::Linear, 1, x, 0.0), want, "{x}");
    }
}

#[test]
fn bits_out_of_range_are_held_to_it() {
    for (asked, given) in [(0, 1), (17, 16), (u32::MAX, 16)] {
        assert_eq!(quantize(Law::Linear, asked, 0.3, 0.0), quantize(Law::Linear, given, 0.3, 0.0));
    }
}

#[test]
fn every_law_is_odd_to_the_bit() {
    for law in LAWS {
        for bits in [1, 4, 8, 16] {
            // Nothing in is plain 0 out, −0 too.
            for x in inputs().into_iter().filter(|x| *x != 0.0) {
                let (up, down) = (quantize(law, bits, x, 0.0), quantize(law, bits, -x, 0.0));
                assert_eq!(down.to_bits(), (-up).to_bits(), "{law:?}, {bits} bits, {x}");
            }
        }
    }
}

#[test]
fn a_law_expands_what_it_compressed() {
    for law in LAWS {
        assert_eq!((compress(law, 0.0), expand(law, 0.0)), (0.0, 0.0));
        assert_eq!(expand(law, 1.0), 1.0);
        for x in inputs() {
            let x = x.clamp(-1.0, 1.0);
            let y = compress(law, x);
            assert!(y.abs() <= 1.0 + 1e-15, "{law:?}, {x}: {y}");
            assert!((expand(law, y) - x).abs() < 1e-12, "{law:?}, {x}");
        }
    }
}

/// `q²/12` for the rounding and `q²/6` for the dither (Vanderkooy and Lipshitz, 1987).
#[test]
fn dithered_the_error_is_a_steady_hiss() {
    let x = half();
    for (bits, want) in [(4, -21.07), (8, -45.15), (12, -69.24), (16, -93.32)] {
        let got = error(Law::Linear, bits, &x, Some(1));
        println!("{bits} bits, TPDF: {got:.2} dB, formula {want}");
        assert!((got - want).abs() < 0.1, "{bits} bits: {got}");
    }
}

/// `q²/12` (Bennett, 1948). Below 6 bits the error follows the sound, so it's shown, not held.
#[test]
fn undithered_the_error_is_a_twelfth_of_a_step_squared() {
    let x = half();
    for bits in [2, 4, 6, 8, 10, 12, 14, 16] {
        let want = -(20.0 * libm::log10(2.0) * f64::from(bits) + 10.0 * libm::log10(1.5));
        let got = error(Law::Linear, bits, &x, None);
        println!("{bits} bits, no dither: {got:.2} dB, formula {want:.2}");
        assert!(bits < 6 || (got - want).abs() < 0.3, "{bits} bits: {got}");
    }
}

#[test]
fn undithered_there_are_no_even_harmonics() {
    let y = crushed(Law::Linear, 8, &at(-40.0), None);
    let amp = |k: f64| tone(&y, k * HZ, RATE, 0, y.len()).0;
    for k in (2..=24).step_by(2) {
        let db = 20.0 * libm::log10((amp(f64::from(k)) / amp(1.0)).max(1e-15));
        assert!(db < -120.0, "harmonic {k}: {db}");
    }
}

#[test]
fn silence_is_silent_or_the_dithers_own_three_levels() {
    for law in LAWS {
        for x in [0.0, -0.0] {
            assert_eq!(quantize(law, 8, x, 0.0).to_bits(), 0.0f64.to_bits(), "{law:?}");
        }
    }
    let q = 1.0 / steps(8);
    let n = 10 * RATE as usize;
    let y = crushed(Law::Linear, 8, &vec![0.0; n], Some(9));
    assert!([-q, 0.0, q].iter().all(|level| y.contains(level)));
    assert!(y.iter().all(|v| [-q, 0.0, q].contains(v)));
    let mean = y.iter().sum::<f64>() / n as f64;
    assert!(mean.abs() < q / 100.0, "{}", mean / q);
}

#[test]
fn past_full_scale_is_full_scale() {
    for law in LAWS {
        for seed in [None, Some(2)] {
            assert_eq!(peak(&crushed(law, 8, &at(6.0), seed)), 1.0, "{law:?}");
        }
    }
}

/// A companded quantizer's signal to its error, where it's flat (Jayant and Noll, 1984): the point
/// of a phone line's law, a quiet voice kept.
#[test]
fn the_phone_laws_keep_a_quiet_sound() {
    let ratio = |law, db| db - error(law, 8, &at(db), None);
    for (law, want, within) in [(Law::Mu, 38.05, 1.5), (Law::A, 38.17, 1.0)] {
        let flat = [-10.0, -20.0, -30.0].map(|db| ratio(law, db));
        println!("{law:?}: {flat:.1?} dB at -10, -20, -30, formula {want}");
        assert!((flat[1] - want).abs() < within, "{law:?}: {flat:?}");
        let (lo, hi) = flat.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        assert!(hi - lo < 1.0, "{law:?} isn't flat: {flat:?}");
    }
    assert!(ratio(Law::Linear, -40.0) < ratio(Law::Mu, -40.0) - 15.0);
}

#[test]
fn the_dither_is_triangular_and_its_own_for_a_seed_a_channel_and_a_value() {
    let n = 200_000u64;
    let (mut mean, mut square, mut inner) = (0.0, 0.0, 0u32);
    for k in 0..n {
        let d = dither(7, 0, k);
        assert!((-1.0..1.0).contains(&d));
        mean += d / n as f64;
        square += d * d / n as f64;
        inner += u32::from(d.abs() < 0.5);
    }
    // A triangle from −1 to 1: variance 1/6, and three quarters of it within a half.
    assert!(mean.abs() < 0.005, "{mean}");
    assert!((square - 1.0 / 6.0).abs() < 0.002, "{square}");
    assert!((f64::from(inner) / n as f64 - 0.75).abs() < 0.005, "{inner}");

    let run = |seed, channel| (0..1_000).map(|k| dither(seed, channel, k).to_bits()).collect::<Vec<_>>();
    assert_eq!(run(7, 0), run(7, 0));
    assert_ne!(run(7, 0), run(8, 0));
    assert_ne!(run(7, 0), run(7, 1));
}
