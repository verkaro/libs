use core_rng::{between, draw};
use dsp_control::find;
use synth_osc::fast::exp2;

use crate::slope::{Curve, Mode, Out, Slope, controls};
use crate::{COVER, Glide};

const RATE: f64 = 96_000.0;
const MODES: [Mode; 4] = [Mode::Slew, Mode::Transient, Mode::Sustained, Mode::Cycle];
const CURVES: [Curve; 3] = [Curve::Linear, Curve::Exp, Curve::Log];

/// Seconds as what a slope takes.
fn secs(s: f64) -> f64 {
    libm::log2(s)
}

fn of(mode: Mode, curve: Curve) -> Slope {
    Slope::new(mode, curve, curve, RATE)
}

/// A slope at rest set going up, whatever its mode, and its samples from the first that moves.
fn risen(mode: Mode, curve: Curve, time: f64, n: usize) -> Vec<Out> {
    let mut s = of(mode, curve);
    (0..n).map(|_| s.next(1.0, 1.0, secs(time), secs(time))).collect()
}

#[test]
fn a_rise_takes_its_time_in_every_mode_and_curve() {
    for time in [0.001, 0.1, 0.123_456, 2.0] {
        let n = (time * RATE).round() as usize;
        for mode in MODES {
            for curve in CURVES {
                let x = risen(mode, curve, time, n + 2);
                let what = format!("{mode:?} {curve:?} {time}");
                if (mode, curve) == (Mode::Slew, Curve::Exp) {
                    // A glide's: 99 parts in 100, and never quite there.
                    let past = 1 + x.iter().position(|o| o.level > 0.99).unwrap();
                    assert!(past.abs_diff(n) <= 1, "{what}: {past} for {n}");
                    assert!(x.iter().all(|o| !o.top), "{what}");
                    continue;
                }
                let top = 1 + x.iter().position(|o| o.top).unwrap();
                assert!(top.abs_diff(n) <= 1, "{what}: {top} for {n}");
                assert!(
                    x[top - 2].level < 1.0 && x[..top - 1].is_sorted_by(|a, b| a.level < b.level),
                    "{what}"
                );
                match mode {
                    // Turned round inside the sample, unless the time is a whole number of them.
                    Mode::Transient | Mode::Cycle => assert!(x[top - 1].level > 0.94, "{what}"),
                    _ => assert!(x[top - 1..].iter().all(|o| o.level == 1.0), "{what}"),
                }
            }
        }
    }
    // The brief's own: 0.1 s is a whole number of samples, so it turns on 1, but for `exp2`'s last digits.
    for curve in CURVES {
        let x = risen(Mode::Transient, curve, 0.1, 9_601);
        let at = 1 + x.iter().position(|o| o.level > 1.0 - 1e-6).unwrap();
        assert!(at.abs_diff(9_600) <= 1, "{curve:?} {at}");
    }
}

/// Between the ends, against the curves written out: an RC toward 1 part in 99 past the end, and the
/// same turned round.
#[test]
fn the_curves_are_what_they_say_and_log_is_exp_mirrored() {
    let n = 9_600;
    let want = |curve, t: f64| match curve {
        Curve::Linear => t,
        Curve::Exp => (1.0 - libm::exp(-COVER * t)) / 0.99,
        Curve::Log => 1.0 - (1.0 - libm::exp(-COVER * (1.0 - t))) / 0.99,
    };
    for curve in CURVES {
        let mut s = of(Mode::Sustained, curve);
        for k in 1..=2 * n {
            let v = s.next(0.0, f64::from(u8::from(k <= n)), secs(0.1), secs(0.1)).level;
            let t = if k <= n { k } else { k - n } as f64 / n as f64;
            let v = if k <= n { v } else { 1.0 - v };
            assert!((v - want(curve, t)).abs() < 2e-9, "{curve:?} {k}: {v}");
        }
        assert_eq!(s.level(), 0.0);
    }
    // A slew's logarithmic, over any distance.
    for (from, to) in [(0.0, 1.0), (-2.0, 3.0), (4.0, -1.0)] {
        let mut s = of(Mode::Slew, Curve::Log);
        s.jump(from);
        for k in 1..=n {
            let v = s.next(to, 0.0, secs(0.1), secs(0.1)).level;
            let t = (v - from) / (to - from);
            assert!((t - want(Curve::Log, k as f64 / n as f64)).abs() < 2e-9, "{from} {to} {k}: {t}");
        }
    }
}

#[test]
fn an_exponential_slew_is_glides_bits() {
    for (i, time) in [-20.0, -9.3, secs(0.1), -1.0, 0.7].into_iter().enumerate() {
        let (mut s, mut g) = (of(Mode::Slew, Curve::Exp), Glide::new(0.0));
        g.set(exp2(time), RATE);
        let (mut arrived, mut to) = (0, 0.0);
        for n in 0..100_000 {
            // A step every 997 samples; every other one is held long enough for a short time to arrive.
            if n % 997 == 0 {
                to = between(-5.0, 5.0, draw(1, i as u64, n, 0));
            }
            let v = s.next(to, 0.0, time, time).level;
            assert_eq!(v.to_bits(), g.advance(to).to_bits(), "{time} {n}");
            arrived += u32::from(v == to);
        }
        assert_eq!(arrived > 0, time < -8.0, "{time}: {arrived}");
    }
}

/// Where each top and bottom of a cycle comes, in samples from 1.
fn turns(curve: Curve, rise: f64, fall: f64, n: usize) -> (Vec<usize>, Vec<usize>) {
    let mut s = of(Mode::Cycle, curve);
    let (mut tops, mut bottoms) = (vec![], vec![]);
    for k in 1..=n {
        let o = s.next(0.0, 0.0, secs(rise), secs(fall));
        assert!((0.0..=1.0).contains(&o.level), "{curve:?} {k}: {}", o.level);
        tops.extend(o.top.then_some(k));
        bottoms.extend(o.bottom.then_some(k));
    }
    (tops, bottoms)
}

#[test]
fn a_cycle_keeps_its_time_with_one_top_and_one_bottom() {
    // The brief's; the same upside down; and three whose times aren't whole samples, the last a
    // period of 30.3 samples, where each turn rounded to a sample would be 3 % out.
    for (rise, fall) in [(0.01, 0.03), (0.03, 0.01), (0.010_003, 0.030_004), (0.000_2, 0.000_115_625)] {
        let period = (rise + fall) * RATE;
        for curve in CURVES {
            let n = (100.0 * period).ceil() as usize + 1;
            let (tops, bottoms) = turns(curve, rise, fall, n);
            let what = format!("{curve:?} {rise} {fall}");
            assert_eq!((tops.len(), bottoms.len()), (100, 100), "{what}");
            for (i, (top, bottom)) in tops.iter().zip(&bottoms).enumerate() {
                assert!((*top as f64 - (i as f64 * period + rise * RATE)).abs() <= 1.01, "{what} {i}: {top}");
                assert!((*bottom as f64 - (i + 1) as f64 * period).abs() <= 1.01, "{what} {i}: {bottom}");
            }
            for ends in [&tops, &bottoms] {
                assert!(ends.windows(2).all(|w| ((w[1] - w[0]) as f64 - period).abs() <= 1.01), "{what}");
            }
        }
    }
}

/// The most a sample can move at the shortest time, with a hair for rounding.
fn fastest(curve: Curve, shortest: f64) -> f64 {
    let pace = 1.0 / (shortest * RATE);
    let most = match curve {
        Curve::Linear => pace,
        Curve::Exp => -libm::expm1(-COVER * pace) * 100.0 / 99.0,
        Curve::Log => libm::expm1(COVER * pace) * 100.0 / 99.0,
    };
    most + 2e-9
}

#[test]
fn times_moved_every_sample_never_jump() {
    for mode in MODES {
        for curve in CURVES {
            let mut s = of(mode, curve);
            let most = fastest(curve, 0.001);
            let (mut was, mut far, mut falls) = (0.0, 0.0f64, 0);
            for n in 0..400_000u32 {
                // 1 ms to 1 s and back, a sine in octaves: 37 Hz, faster than most of the falls.
                let t = libm::sin(f64::from(n) * 37.0 / RATE * std::f64::consts::TAU);
                let fall = secs(0.001) * (0.5 - 0.5 * t);
                let on = f64::from(u8::from(n % 5_000 < 2_500));
                let o = s.next(on, on, secs(0.002), fall);
                far = far.max((o.level - was).abs());
                falls += u32::from(o.bottom);
                was = o.level;
            }
            assert!(far <= most, "{mode:?} {curve:?}: {far} over {most}");
            // It got somewhere, and fast: this isn't a slope standing still.
            assert!(far > 0.4 * most && falls > 20, "{mode:?} {curve:?}: {far} of {most}, {falls} falls");
        }
    }
}

/// The same with everything else changed too: the mode and curves, at random, as it runs.
#[test]
fn a_change_of_mode_or_curve_goes_on_from_the_level() {
    let mut s = of(Mode::Slew, Curve::Linear);
    let (mut was, mut far) = (0.0, 0.0f64);
    let most = fastest(Curve::Log, 0.001).max(fastest(Curve::Exp, 0.001));
    for n in 0..400_000u64 {
        let d = |what, k: usize| (draw(3, 0, n / 700, what) * k as f64) as usize;
        (s.mode, s.rise, s.fall) = (MODES[d(0, 4)], CURVES[d(1, 3)], CURVES[d(2, 3)]);
        let (input, gate) = (d(3, 2) as f64, d(4, 2) as f64);
        let time = secs(0.001) * draw(3, 0, n / 700, 5);
        let v = s.next(input, gate, time, time).level;
        assert!((0.0..=1.0).contains(&v), "{n}: {v}");
        far = far.max((v - was).abs());
        was = v;
    }
    assert!(far <= most, "{far} over {most}");
    // Left far outside 0 to 1 by a slew, it comes back at its own pace, from either side.
    for mode in [Mode::Transient, Mode::Sustained, Mode::Cycle] {
        for (curve, at) in CURVES.into_iter().flat_map(|c| [(c, 5.0), (c, -3.0)]) {
            let mut s = of(mode, curve);
            s.jump(at);
            let first = s.next(0.0, 0.0, secs(0.1), secs(0.1)).level;
            assert!((first - at).abs() < 0.01, "{mode:?} {curve:?} {at}: {first}");
            for _ in 0..200_000 {
                s.next(0.0, 0.0, secs(0.1), secs(0.1));
            }
            assert!((0.0..=1.0).contains(&s.level()), "{mode:?} {curve:?} {at}: {}", s.level());
        }
    }
}

#[test]
fn a_transient_goes_once_a_gate_however_long_and_again_from_where_it_is() {
    let t = secs(0.01);
    for gate in [1, 100, 5_000] {
        let mut s = of(Mode::Transient, Curve::Exp);
        let x: Vec<Out> = (0..5_000).map(|n| s.next(0.0, f64::from(u8::from(n < gate)), t, t)).collect();
        assert_eq!(x.iter().filter(|o| o.top).count(), 1);
        assert_eq!(x.iter().filter(|o| o.bottom).count(), 1);
        assert_eq!(s.level(), 0.0);
    }
    let mut s = of(Mode::Transient, Curve::Linear);
    for n in 0..1_440 {
        s.next(0.0, f64::from(u8::from(n == 0)), t, t);
    }
    assert!((s.level() - 0.5).abs() < 1e-9, "half way down: {}", s.level());
    let up = s.next(0.0, 1.0, t, t).level;
    assert!((up - 0.5 - 1.0 / 960.0).abs() < 1e-9, "{up}");
    let more = (0..).position(|_| s.next(0.0, 1.0, t, t).top).unwrap();
    assert!(more.abs_diff(479) <= 1, "{more}");
}

#[test]
fn a_sustained_follows_its_gate_and_a_noisy_gate_is_one_gate() {
    let t = secs(0.01);
    let mut s = of(Mode::Sustained, Curve::Linear);
    // Let go half way up: down from there, in half the time.
    for _ in 0..480 {
        s.next(0.0, 1.0, t, t);
    }
    let down = 1 + (0..).position(|_| s.next(0.0, 0.0, t, t).bottom).unwrap();
    assert!(down.abs_diff(480) <= 1, "{down}");
    assert!(!s.next(0.0, 0.0, t, t).bottom, "at rest it says nothing");
    // Between the two marks the gate is what it was.
    for (gate, high) in
        [(0.59, false), (0.6, true), (0.41, true), (f64::NAN, true), (0.4, false), (0.55, false)]
    {
        let was = s.level();
        let now = s.next(0.0, gate, t, t).level;
        assert_eq!(now > was, high, "{gate}: {was} {now}");
    }
}

#[test]
fn what_isnt_a_number_or_is_far_too_much_does_no_harm() {
    let odd = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -2_000.0, 2_000.0, 0.0, -5.0, 1.0];
    for mode in MODES {
        for curve in CURVES {
            let mut s = of(mode, curve);
            for n in 0..20_000 {
                let d = |what| odd[(draw(9, 0, n, what) * odd.len() as f64) as usize];
                let input = if d(0).abs() > 1_000.0 { d(0) * 1e300 } else { d(0) };
                let v = s.next(input, d(1), d(2), d(3)).level;
                assert!(
                    v.is_finite() && (mode == Mode::Slew || (0.0..=1.0).contains(&v)),
                    "{mode:?} {n}: {v}"
                );
            }
        }
    }
    // An input that stops being a number holds it where it is.
    let mut s = of(Mode::Slew, Curve::Linear);
    let v = s.next(1.0, 0.0, 0.0, 0.0).level;
    assert_eq!(s.next(f64::NAN, 0.0, 0.0, 0.0), Out { level: v, top: false, bottom: false });
}

#[test]
fn a_fresh_run_and_a_reused_step_give_the_same_bits() {
    // The second has its steps worked out again every sample.
    for (mode, curve) in MODES.into_iter().flat_map(|m| CURVES.map(|c| (m, c))) {
        let (mut a, mut b) = (of(mode, curve), of(mode, curve));
        for n in 0..20_000u64 {
            let on = f64::from(u8::from(n % 3_000 < 1_500));
            let time = secs(between(0.001, 0.05, draw(5, 0, n / 100, 0)));
            b.forget();
            let (x, y) = (a.next(on, on, time, time), b.next(on, on, time, time));
            assert_eq!(
                (x.level.to_bits(), x.top, x.bottom),
                (y.level.to_bits(), y.top, y.bottom),
                "{mode:?} {n}"
            );
        }
    }
}

#[test]
fn the_controls_are_sound_and_read_as_times() {
    dsp_control::check(controls()).unwrap();
    let c = |id| find(controls(), id).unwrap();
    for (typed, want) in [("1 ms", 0.001), ("400 ms", 0.4), ("1.5 s", 1.5), ("600 s", 600.0)] {
        let v = exp2(c("rise").parse(typed).unwrap());
        assert!((v / want - 1.0).abs() < 0.004, "{typed}: {v}");
    }
    assert_eq!(c("rise").read("rise", "10 min"), Ok(libm::log2(600.0)));
    assert!(c("rise").read("rise", "11 min").is_err());
    assert_eq!(c("fall").format(c("fall").default), "\u{2212}1.32 (401 ms)");
    // Their positions are in the enums' order.
    for (id, word, n) in [("mode", "slew", Mode::Slew as u8), ("mode", "cycle", Mode::Cycle as u8)] {
        assert_eq!(c(id).parse(word), Some(f64::from(n)));
    }
    for id in ["rise.curve", "fall.curve"] {
        assert_eq!(c(id).parse("logarithmic"), Some(f64::from(Curve::Log as u8)));
        assert_eq!(c(id).parse("exp"), Some(f64::from(Curve::Exp as u8)));
    }
}

/// What it costs, printed and never judged: `cargo test -p synth-env cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: u32 = 200_000;
    let time = |name: &str, f: &mut dyn FnMut(u32) -> f64| {
        let t = std::time::Instant::now();
        let mut sum = 0.0;
        for i in 0..N {
            sum += f(std::hint::black_box(i));
        }
        std::hint::black_box(sum);
        eprintln!("{name}: {:.1} ns a sample", t.elapsed().as_nanos() as f64 / f64::from(N));
    };
    for curve in CURVES {
        let mut s = of(Mode::Cycle, curve);
        time(&format!("cycle, {curve:?}, times held"), &mut |_| s.next(0.0, 0.0, -5.0, -4.0).level);
        let mut s = of(Mode::Cycle, curve);
        time(&format!("cycle, {curve:?}, both times moving"), &mut |i| {
            let t = f64::from(i % 1000) * 1e-3 - 5.0;
            s.next(0.0, 0.0, t, t + 1.0).level
        });
        let mut s = of(Mode::Slew, curve);
        time(&format!("slew, {curve:?}, times held"), &mut |i| {
            s.next(f64::from(i / 4096 % 2), 0.0, -5.0, -4.0).level
        });
    }
}

/// It's a thousandth of 1 by its tail, and wasn't long before.
#[test]
fn its_tail_is_as_long_as_it_says() {
    let rate = 48_000.0;
    for mode in [Mode::Slew, Mode::Transient, Mode::Sustained] {
        for fall in [Curve::Linear, Curve::Exp, Curve::Log] {
            let mut s = Slope::new(mode, Curve::Linear, fall, rate);
            let (up, down) = (-5.0, -4.0);
            let f = s.facts(up, down);
            println!("{mode:?} {fall:?}: {f:?}");
            assert_eq!((f.latency, f.memory), (0, dsp_control::Memory::FromStart));
            // A transient's gate is one sample; the others' lasts until they're up.
            let on = if mode == Mode::Transient { 1 } else { 10_000 };
            let y: Vec<f64> = (0..on + 2 * f.tail)
                .map(|k| if k < on { 1.0 } else { 0.0 })
                .map(|v| s.next(v, v, up, down).level)
                .collect();
            let ends = y.iter().rposition(|v| *v > 1e-3).unwrap() + 1 - on;
            assert!(
                ends <= f.tail && ends as f64 > 0.9 * f.tail as f64,
                "{mode:?} {fall:?}: {ends}, {}",
                f.tail
            );
        }
    }
    let cycle = Slope::new(Mode::Cycle, Curve::Linear, Curve::Linear, rate);
    assert_eq!(cycle.facts(0.0, 0.0), dsp_control::Facts::SOURCE);
}
