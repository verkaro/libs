use std::f64::consts::TAU;

use analyze_testkit::measure::tone;

use super::*;

const RATE: u32 = 48_000;

fn sine(hz: f64, n: usize) -> f64 {
    (TAU * hz * n as f64 / f64::from(RATE)).sin()
}

#[test]
fn a_whole_delay_is_the_sample_to_the_bit() {
    let mut d = Delay::new(100);
    for n in 0..1000 {
        d.write(sine(317.0, n + 1));
        for back in [1usize, 2, 63, 100] {
            if n >= back + 2 {
                assert_eq!(d.read(back as f64).to_bits(), sine(317.0, n + 1 - back).to_bits());
            }
        }
    }
}

/// Four samples make a cubic, so a cubic comes back as it was, wherever it's read.
#[test]
fn a_cubic_is_read_exactly() {
    let y = |t: f64| 3.0 - 0.5 * t + 0.02 * t * t - 0.0001 * t * t * t;
    let mut d = Delay::new(64);
    for n in 0..300 {
        d.write(y(n as f64));
        if n > 70 {
            for delay in [1.0, 1.25, 7.5, 33.9, 63.999] {
                let want = y(n as f64 - delay);
                assert!((d.read(delay) - want).abs() < 1e-9, "{n} {delay}");
            }
        }
    }
}

#[test]
fn a_low_tone_comes_back_between_the_samples() {
    let mut d = Delay::new(64);
    for n in 0..2000 {
        d.write(sine(500.0, n));
        if n > 70 {
            let delay = 20.37;
            let want = (TAU * 500.0 * (n as f64 - delay) / f64::from(RATE)).sin();
            assert!((d.read(delay) - want).abs() < 1e-5, "{n}");
        }
    }
}

/// A delay shrinking by a hundredth of a sample a sample raises a pitch by a hundredth.
#[test]
fn a_moving_read_shifts_the_pitch() {
    let mut d = Delay::new(700);
    let mut out = Vec::new();
    for n in 0..49_000 {
        d.write(sine(1000.0, n));
        if n >= 1000 {
            out.push(d.read(600.0 - 0.01 * (n - 1000) as f64));
        }
    }
    let a = tone(&out, 1010.0, RATE, 0, 48_000).0;
    assert!((a - 1.0).abs() < 0.005, "{a}");
    assert!(tone(&out, 1000.0, RATE, 0, 48_000).0 < 0.01);
}

#[test]
fn a_delay_is_held_to_the_line() {
    let mut d = Delay::new(10);
    for n in 1..=40 {
        d.write(f64::from(n));
    }
    assert_eq!(d.read(0.0), d.read(MIN));
    assert_eq!(d.read(-5.0), 39.0);
    assert_eq!(d.read(f64::NAN), 39.0);
    assert_eq!(d.read(1e9), 30.0);
    assert_eq!(d.max(), 10.0);
    d.clear();
    assert_eq!(d.read(5.0), 0.0);
}
