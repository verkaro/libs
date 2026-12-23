use core_rng::{between, draw};
use core_units::db_to_gain;

use super::*;

/// `n` numbers from `lo` to `hi`, the same every run.
fn random(what: u64, n: u64, lo: f64, hi: f64) -> impl Iterator<Item = f64> {
    (0..n).map(move |i| between(lo, hi, draw(1, 0, i, what)))
}

#[test]
fn a_linear_vca_is_the_control_signal() {
    let v = Vca::new(Law::Linear, 0.0);
    for x in random(0, 1000, -1.0, 1.0) {
        assert_eq!(v.run(x, 0.0), 0.0);
        assert_eq!(v.run(x, -0.5), 0.0);
        assert_eq!(v.run(x, f64::NAN), 0.0);
        assert_eq!(v.run(x, 1.0), x);
        assert_eq!(v.run(x, 0.25), x * 0.25);
        assert_eq!(v.run(x, 2.0), x * 2.0);
    }
}

#[test]
fn an_exponential_vca_is_the_control_signal_in_decibels() {
    for span_db in [20.0, vca::SPAN_DB, 120.0] {
        let v = Vca::new(Law::Exp { span_db }, 0.0);
        for x in random(0, 1000, -1.0, 1.0) {
            assert_eq!(v.run(x, 1.0), x);
            assert_eq!(v.run(x, 0.5), x * db_to_gain(-span_db / 2.0));
            for shut in [0.0, -1.0, f64::NAN] {
                assert_eq!(v.run(x, shut), 0.0);
            }
            // Past 1 it's no louder.
            assert_eq!(v.run(x, 1.5), x);
        }
        // Just open, it's the whole span down.
        assert!((core_units::gain_to_db(v.gain(1e-12)) + span_db).abs() < 1e-6);
        // It only ever rises.
        let gains: Vec<f64> = (0..=1000).map(|i| v.gain(f64::from(i) / 1000.0)).collect();
        assert!(gains.windows(2).all(|w| w[0] < w[1]));
    }
}

#[test]
fn bleed_keeps_a_vca_from_closing() {
    for law in [Law::Linear, Law::Exp { span_db: 60.0 }] {
        let v = Vca::new(law, 0.01);
        assert_eq!(v.run(0.5, 0.0), 0.5 * 0.01);
        assert_eq!(v.run(0.5, -1.0), 0.5 * 0.01);
        assert_eq!(v.run(0.5, 1.0), 0.5 * 1.01);
    }
}

#[test]
fn a_mix_is_each_input_at_its_level() {
    assert_eq!(mix(&[1.0, 0.5, 0.0], &[0.25, -1.0, 9.0]), -0.25);
    assert_eq!(mix(&[], &[]), 0.0);
    // What has no partner isn't counted.
    assert_eq!(mix(&[1.0], &[0.5, 0.5]), 0.5);
    assert_eq!(mix(&[1.0, 1.0], &[0.5]), 0.5);
}

#[test]
fn scaling_and_moving() {
    for x in random(0, 1000, -2.0, 2.0) {
        assert_eq!(scale(x, 0.0), 0.0);
        assert_eq!(scale(x, 1.0), x);
        assert_eq!(scale(x, -1.0), -x);
        // Held to −1 to 1.
        assert_eq!(scale(x, 3.0), x);
        assert_eq!(scale(x, -3.0), -x);
        assert_eq!(offset(x, 0.0), x);
        assert_eq!(offset(x, 0.25), x + 0.25);
    }
}

/// Two sines through each: a ring gives their sum and difference alone, AM keeps the first.
#[test]
fn ring_loses_the_carrier_and_am_keeps_it() {
    let w = |hz: f64, i: u32| 2.0 * std::f64::consts::PI * hz * f64::from(i) / 48_000.0;
    for i in 0..48_000 {
        let (x, m) = (libm::cos(w(1000.0, i)), libm::cos(w(300.0, i)));
        let sides = 0.5 * libm::cos(w(1300.0, i)) + 0.5 * libm::cos(w(700.0, i));
        assert!((ring(x, m) - sides).abs() < 1e-9, "{i}");
        assert!((am(x, m) - (0.5 * x + 0.5 * sides)).abs() < 1e-9, "{i}");
    }
    assert_eq!([am(0.5, 1.0), am(0.5, 0.0), am(0.5, -1.0)], [0.5, 0.25, 0.0]);
}

#[test]
fn a_pitch_in_hz_and_back() {
    assert_eq!(pitch::hz(0.0), 440.0);
    assert_eq!(pitch::octaves(440.0), 0.0);
    for (octaves, hz) in [(1.0, 880.0), (-1.0, 220.0), (-4.0, 27.5), (0.25, 523.251_130_601_197_3)] {
        assert!((pitch::hz(octaves) / hz - 1.0).abs() < 1e-9, "{octaves}");
        assert!((pitch::octaves(hz) - octaves).abs() < 1e-12, "{hz}");
    }
    for o in random(0, 10_000, -6.0, 6.0) {
        assert!((pitch::octaves(pitch::hz(o)) - o).abs() < 2e-9, "{o}");
    }
    assert_eq!(pitch::octaves(0.0), f64::NEG_INFINITY);
}

/// Within 1e-15 up to a volt, and 1e-15 of the voltage past it: 10 V's last bit is already
/// 1.8e-15.
#[test]
fn buchlas_volts_and_back() {
    assert_eq!(pitch::from_buchla(1.2), 1.0);
    assert_eq!(pitch::to_buchla(1.0), 1.2);
    for v in random(0, 100_000, -15.0, 15.0) {
        let back = pitch::to_buchla(pitch::from_buchla(v));
        assert!((back - v).abs() <= 1e-15 * v.abs().max(1.0), "{v}: {back}");
    }
}

#[test]
fn a_pitch_goes_to_the_nearest_step_or_the_one_below() {
    let near = |o| quantize(o, &CHROMATIC, Mode::Nearest);
    // 48 cents and 60.
    assert_eq!(near(0.04), 0.0);
    assert_eq!(near(0.05), 1.0 / 12.0);
    // Over the octave's line, and under 0.
    assert_eq!(near(0.99), 1.0);
    assert_eq!(near(-0.04), 0.0);
    assert_eq!(near(-0.05), -1.0 + 1100.0 / 1200.0);
    // Halfway goes down: 600 cents, in a scale of octaves.
    assert_eq!(quantize(0.5, &[0.0], Mode::Nearest), 0.0);

    let below = |o| quantize(o, &MAJOR, Mode::Below);
    assert_eq!(below(0.99), 1100.0 / 1200.0);
    assert_eq!(below(399.0 / 1200.0), 200.0 / 1200.0);
    assert_eq!(below(-0.01), -1.0 + 1100.0 / 1200.0);
}

#[test]
fn a_pitch_on_the_scale_stays_there() {
    // Just intonation too, and a scale out of order that doesn't start at 0.
    let just = [0.0, 203.91, 386.314, 498.045, 701.955, 884.359, 1088.269];
    let odd = [900.0, 150.0, 1199.0];
    for scale in [&CHROMATIC[..], &MAJOR, &just, &odd] {
        for mode in [Mode::Nearest, Mode::Below] {
            for o in random(0, 10_000, -6.0, 6.0) {
                let q = quantize(o, scale, mode);
                assert_eq!(quantize(q, scale, mode).to_bits(), q.to_bits(), "{o} {mode:?}");
                let cents = (q - q.floor()) * 1200.0;
                assert!(scale.iter().any(|c| (c - cents).abs() < 1e-6 || cents > 1200.0 - 1e-6), "{o}");
                match mode {
                    Mode::Nearest => assert!((q - o).abs() <= 0.5),
                    Mode::Below => assert!(q <= o + 1e-9 && o - q < 1.0),
                }
            }
        }
    }
}

/// A key's pitch is a count of semitones over 12, and a step is octaves and cents: the last bit
/// may differ, and the key must not drop a semitone for it.
#[test]
fn a_key_played_is_its_own_step() {
    let mut differ = 0;
    for key in 0..128 {
        let o = (f64::from(key) - 69.0) / 12.0;
        for mode in [Mode::Nearest, Mode::Below] {
            let q = quantize(o, &CHROMATIC, mode);
            assert!((q - o).abs() < 1e-12, "{key} {mode:?}: {o} {q}");
            differ += u32::from(q > o);
        }
    }
    assert!(differ > 0, "no key was a bit under its step, so this proved nothing");
}

#[test]
fn what_cant_be_quantized_is_left() {
    for mode in [Mode::Nearest, Mode::Below] {
        assert_eq!(quantize(0.3, &[], mode), 0.3);
        assert!(quantize(f64::NAN, &CHROMATIC, mode).is_nan());
        assert_eq!(quantize(f64::INFINITY, &CHROMATIC, mode), f64::INFINITY);
        assert_eq!(quantize(f64::NEG_INFINITY, &CHROMATIC, mode), f64::NEG_INFINITY);
    }
}

#[test]
fn the_controls_are_sound() {
    dsp_control::check(vca::controls()).unwrap();
    dsp_control::check(mixer::controls()).unwrap();
}

/// What each costs, printed and never judged: `cargo test -p synth-cv cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: u32 = 200_000;
    let cv: Vec<f64> = random(0, 4096, 0.0, 1.0).collect();
    let time = |name: &str, f: &dyn Fn(f64) -> f64| {
        let t = std::time::Instant::now();
        let mut sum = 0.0;
        for i in 0..N as usize {
            sum += f(std::hint::black_box(cv[i % cv.len()]));
        }
        std::hint::black_box(sum);
        eprintln!("{name}: {:.1} ns a sample", t.elapsed().as_nanos() as f64 / f64::from(N));
    };
    let (lin, exp) = (Vca::new(Law::Linear, 0.0), Vca::new(Law::Exp { span_db: 60.0 }, 0.0));
    time("linear VCA", &|v| lin.run(0.5, v));
    time("exponential VCA", &|v| exp.run(0.5, v));
    time("a mix of four", &|v| mix(&[v, 0.5, 0.25, 1.0], &[0.5, v, 0.5, v]));
    time("pitch::hz", &pitch::hz);
    time("quantize, chromatic", &|v| quantize(v, &CHROMATIC, Mode::Nearest));
}

/// What comes out hangs on this sample alone: the same whatever came before, and silence after silence.
#[test]
fn it_keeps_nothing() {
    use dsp_control::{Aliasing, Memory};
    println!("{FACTS:?}");
    assert_eq!(
        (FACTS.latency, FACTS.tail, FACTS.memory, FACTS.aliasing),
        (0, 0, Memory::None, Aliasing::None)
    );
    let vca = Vca::new(Law::Exp { span_db: 60.0 }, 0.0);
    let all = |x: f64| [vca.run(x, 0.4), mix(&[0.5, 1.0], &[x, x]), scale(x, -0.5), ring(x, 0.7), am(x, 0.7)];
    let first = all(0.3);
    random(1, 1_000, -1.0, 1.0).for_each(|x| {
        all(x);
    });
    assert_eq!(all(0.3), first);
    assert_eq!(all(0.0).map(f64::abs), [0.0; 5]);
}
