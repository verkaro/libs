use analyze_testkit::db;
use analyze_testkit::measure::{spectrum, worst_product_below};
use analyze_testkit::signal::telling;
use core_rng::{between, draw};

use crate::sync::Synced;
use crate::tests::{SHAPES, assayed};
use crate::{MAX_STEP, Osc, Shape};

const RATE: u32 = 96_000;

/// `n` samples of a slave at `ratio` times its master's `hz`, once both have been going for a while.
fn synced(shape: Shape, hz: f64, ratio: f64, n: usize) -> Vec<f64> {
    let mut one = source(shape, hz, move |_| ratio);
    (0..1000).for_each(|_| {
        one();
    });
    (0..n).map(|_| one()).collect()
}

/// A slave and its master, a sample at a time: `ratio` is of the sample's number.
fn source(shape: Shape, hz: f64, ratio: impl Fn(usize) -> f64) -> impl FnMut() -> f64 {
    let (mut master, mut slave, mut k) = (Osc::new(0.0), Synced::new(0.0), 0);
    let low = hz / RATE as f64;
    move || {
        master.next(Shape::Saw, low);
        k += 1;
        slave.next(shape, low * ratio(k - 1), master.wrapped())
    }
}

/// The wave with nothing rounded, `p` 0 up to 1, written out again here. No sine: it's checked by what
/// folds back.
fn unrounded(shape: Shape, p: f64) -> f64 {
    match shape {
        Shape::Saw => p + p - 1.0,
        Shape::ReverseSaw => 1.0 - p - p,
        Shape::Triangle => (4.0 * p - 1.0).min(3.0 - 4.0 * p),
        Shape::TriSaw => (3.0 * p - 1.0).min(1.0 - p),
        Shape::Pulse(w) if p < w => 2.0 - w - w,
        Shape::Pulse(w) => -w - w,
        Shape::Sine => unreachable!(),
    }
}

/// What folds back below 20 kHz, dB under the loudest harmonic there is. A synced wave's true tones are all
/// on its master's harmonics, whatever the slave's pitch.
fn folded(x: &[f64], hz: f64) -> f64 {
    let s = spectrum(x);
    let first = s[(hz * x.len() as f64 / RATE as f64).round() as usize];
    let loudest = s[1..].iter().fold(0.0f64, |a, v| a.max(*v));
    db(worst_product_below(x, hz, RATE, 0, 20_000.0).0 * first / loudest)
}

#[test]
fn wrapped_says_where_the_cycle_ended() {
    let mut o = Osc::new(0.5);
    assert_eq!(o.wrapped(), None);
    // 0.5, 0.75, then 1 exactly, at the end of its step.
    let seen: Vec<_> = (0..4).map(|_| (o.next(Shape::Saw, 0.25), o.wrapped()).1).collect();
    assert_eq!(seen, [None, Some(1.0), None, None]);
    // And back over 0 at the start of a step.
    o.set_phase(0.0);
    let seen: Vec<_> = (0..4).map(|_| (o.next_tz(Shape::Saw, -0.25), o.wrapped()).1).collect();
    assert_eq!(seen, [Some(0.0), None, None, None]);
    o.set_phase(0.1);
    o.next_tz(Shape::Saw, -0.4);
    assert_eq!(o.wrapped(), Some(0.25));
    // Set somewhere, it hasn't got there by itself.
    o.set_phase(0.0);
    assert_eq!(o.wrapped(), None);
    // Under 0 by less than a float can say, it's at 0 still.
    o.next_tz(Shape::Saw, -1e-20);
    assert_eq!((o.phase(), o.wrapped()), (0.0, None));

    // However the step moves, the ends counted are the cycles gone.
    let (mut o, mut gone, mut ends) = (Osc::new(0.0), 0.0, 0i64);
    for k in 0..1_000_000 {
        let step = between(-MAX_STEP, MAX_STEP, draw(3, 0, k, 0));
        o.next_tz(Shape::Sine, step);
        gone += step;
        if let Some(at) = o.wrapped() {
            assert!((0.0..=1.0).contains(&at));
            ends += if step > 0.0 { 1 } else { -1 };
        }
    }
    assert!((gone - (ends as f64 + o.phase())).abs() < 1e-6, "{gone} {ends}");
}

/// In step with its master, or with none, it's the oscillator it would have been.
#[test]
fn a_slave_that_isnt_moved_is_its_own_wave_a_sample_late() {
    let mut worst = 0.0f64;
    for shape in SHAPES {
        for hz in [55.0, 997.0, 4_999.0, 20_011.0] {
            for sign in [1.0, -1.0] {
                for has_master in [true, false] {
                    let step = sign * hz / RATE as f64;
                    let (mut own, mut slave) = (Osc::new(0.0), Synced::new(0.0));
                    let mut last = 0.0;
                    for k in 0..100_000 {
                        let v = own.next_tz(shape, step);
                        let late = slave.next(shape, step, own.wrapped().filter(|_| has_master));
                        // The first is rounded as if it had been going before, and a slave's isn't.
                        let off = if k == 1 { 0.0 } else { (late - last).abs() };
                        worst = worst.max(off);
                        assert!(off < 1e-12, "{shape:?} at {hz}, {k}: {off:e}");
                        last = v;
                    }
                }
            }
        }
    }
    println!("a slave in step against its own wave: {worst:.1e}");
}

/// 2.5 times the master: cut half way through its third cycle, so the period is the master's.
#[test]
fn the_period_is_the_masters() {
    for shape in SHAPES {
        let x = synced(shape, 1000.0, 2.5, RATE as usize);
        let apart = |by: usize| x.windows(by + 1).fold(0.0f64, |a, w| a.max((w[by] - w[0]).abs()));
        assert!(apart(96) < 1e-9, "{shape:?}: {}", apart(96));
        // Not a fraction of it, nor the slave's own two cycles.
        for by in [1, 38, 48, 77, 95, 97] {
            assert!(apart(by) > 0.02, "{shape:?} {by}");
        }
    }
}

/// Every jump and corner, against the wave itself: polyBLEP and polyBLAMP are what's left when a wave made of
/// straight lines is averaged by a triangle two samples wide, so that average, summed the long way from the
/// phases as formulas of time, is what should come out. The slave goes either way at any speed, the master
/// too, their ends land on each other, and a pulse's width moves all the while.
#[test]
fn every_jump_is_rounded_once_and_where_it_is() {
    const PARTS: usize = 1000;
    let mut worst = 0.0f64;
    for i in 0..400u64 {
        let of = |what: u64, lo: f64, hi: f64| between(lo, hi, draw(9, i, 0, what));
        let shape = [Shape::Saw, Shape::ReverseSaw, Shape::Triangle, Shape::TriSaw, Shape::Pulse(0.0)];
        let shape = shape[i as usize % 5];
        let (step, low) = (of(0, -MAX_STEP, MAX_STEP), of(1, -0.3, 0.3));
        let (start, master_start) = (of(2, 0.0, 1.0), of(3, 0.0, 1.0));
        let (width, widens) = (of(4, 0.3, 0.7), of(5, -0.004, 0.004));
        let at = |t: f64| match shape {
            Shape::Pulse(_) => Shape::Pulse(width + widens * t),
            shape => shape,
        };
        let wave = |t: f64| {
            // When the master last ended a cycle, if it has.
            let cycles = (master_start + low * t).floor() + if low < 0.0 { 1.0 } else { 0.0 };
            let since = t - (cycles - master_start) / low;
            let whole = if low < 0.0 { cycles <= 0.0 } else { cycles >= 1.0 };
            let p = if whole { step * since } else { start + step * t };
            unrounded(at(t), p.rem_euclid(1.0))
        };
        let (mut master, mut slave) = (Osc::new(master_start), Synced::new(start));
        for k in 0..60 {
            master.next_tz(Shape::Sine, low);
            let got = slave.next(at(k as f64), step, master.wrapped());
            // Its first two are silence, and a start.
            if k < 2 {
                continue;
            }
            let mean: f64 = (0..2 * PARTS)
                .map(|j| {
                    let away = (j as f64 + 0.5) / PARTS as f64 - 1.0;
                    (1.0 - away.abs()) * wave((k - 1) as f64 + away) / PARTS as f64
                })
                .sum();
            worst = worst.max((got - mean).abs());
            assert!((got - mean).abs() < 5e-3, "{i}, {shape:?} by {step}, {low}, at {k}: {got}, not {mean}");
        }
    }
    println!("against the wave averaged the long way: {worst:.1e}");
}

/// A slave swept from twice its master to eight times: no DC but the wave's own, which is worked out from
/// its last cycle, cut short.
#[test]
fn a_sweep_has_no_dc_of_its_own_making() {
    let own = |shape: Shape, ratio: f64| {
        let (part, n) = (ratio.fract(), 20_000);
        (0..n).map(|k| unrounded(shape, part * (f64::from(k) + 0.5) / f64::from(n))).sum::<f64>()
            / f64::from(n)
            * part
            / ratio
    };
    for shape in SHAPES.into_iter().filter(|s| *s != Shape::Sine) {
        let mut worst = 0.0f64;
        for k in 0..=60 {
            let ratio = 2.0 + 0.1 * f64::from(k);
            let own = own(shape, ratio);
            for hz in [110.0, 440.0, 1000.0] {
                let x = synced(shape, telling(hz, 9_600, RATE), ratio, 9_600);
                worst = worst.max((x.iter().sum::<f64>() / 9_600.0 - own).abs());
            }
        }
        println!("{shape:?}: {:.0} dB of DC that isn't the wave's", db(worst));
        assert!(worst < 1e-4, "{shape:?}: {worst:e}");
    }
    // Moving as it plays, and a pulse's width with it; and a slave thrown about past its limits.
    let n = 2 * RATE as usize;
    for shape in SHAPES {
        let mut one = source(shape, 110.0, |k| 2.0 + 6.0 * k as f64 / n as f64);
        assert!((0..n).all(|_| one().abs() < 1.75), "{shape:?}");
        let mut slave = Synced::new(0.3);
        for k in 0..200_000 {
            let of = |what, lo, hi| between(lo, hi, draw(4, 0, k, what));
            let master = (of(0, 0.0, 1.0) < 0.3).then(|| of(1, -0.1, 1.1));
            let shape = if let Shape::Pulse(_) = shape { Shape::Pulse(of(2, -0.1, 1.1)) } else { shape };
            assert!(slave.next(shape, of(3, -1.0, 1.0), master).abs() < 4.0, "{shape:?} {k}");
        }
    }
}

/// Not a number, from a cable, is one bad sample at the most and never a panic: this runs on JACK's thread.
#[test]
fn not_a_number_is_got_over() {
    const NAN: f64 = f64::NAN;
    for shape in SHAPES {
        let wide = if let Shape::Pulse(_) = shape { Shape::Pulse(NAN) } else { shape };
        let mut slave = Synced::new(0.3);
        for k in 0..100 {
            slave.next(shape, 0.1, (k % 7 == 0).then_some(0.4));
            slave.next(shape, 0.1, Some(NAN));
            slave.next(shape, NAN, Some(0.5));
            slave.next(wide, 0.1, Some(0.5));
            slave.next(shape, 0.1, None);
            slave.next(shape, 0.1, None);
            assert!(slave.next(shape, 0.1, None).is_finite(), "{shape:?} {k}");
        }
    }
}

/// The engine reads one row's worth, and agrees.
#[test]
fn assays_engine_reads_what_folds_back_the_same() {
    let n = RATE as usize / 5;
    let hz = telling(1000.0, n, RATE);
    let check = format!(
        "measure = \"aliasing\"\nat_hz = {hz}\nat_dbfs = -6\nsettle_secs = 0.2\nbelow_hz = 20000\nexpect = {{ max = -40 }}"
    );
    let engines = assayed(RATE, &check, || source(Shape::Saw, hz, |_| 2.5));
    let ours = db(worst_product_below(&synced(Shape::Saw, hz, 2.5, n), hz, RATE, 0, 20_000.0).0);
    println!("a saw at 2.5 times {hz}: {engines:.2} dB by the engine, {ours:.2} here");
    assert!((engines - ours).abs() < 0.01, "{engines} {ours}");
}

/// The header's table. Each is held to what it was, within 1 dB.
#[test]
fn what_folds_back_is_the_headers() {
    let n = RATE as usize / 5;
    let ratios: Vec<f64> = (0..=60).map(|k| 2.0 + 0.1 * f64::from(k)).collect();
    let mut wrong = vec![];
    for (shape, was) in [
        (Shape::Saw, [-61.0, -51.0, -43.0]),
        (Shape::Pulse(0.5), [-61.0, -51.0, -46.0]),
        (Shape::Triangle, [-79.0, -66.0, -60.0]),
        (Shape::Sine, [-90.0, -78.0, -70.0]),
    ] {
        for (hz, was) in [110.0, 440.0, 1000.0].into_iter().zip(was) {
            let hz = telling(hz, n, RATE);
            let (mut worst, mut plain) = ((-300.0, 0.0), (-300.0, 0.0));
            for &r in &ratios {
                let got = folded(&synced(shape, hz, r, n), hz);
                worst = if got > worst.0 { (got, r) } else { worst };
                // Sent back to 0 the sample after, its own jumps rounded and the reset not.
                let (mut master, mut slave) = (Osc::new(0.0), Osc::new(0.0));
                let x: Vec<f64> = (0..1000 + n)
                    .map(|_| {
                        master.next(Shape::Saw, hz / RATE as f64);
                        let v = slave.next(shape, r * hz / RATE as f64);
                        if master.wrapped().is_some() {
                            slave.set_phase(0.0);
                        }
                        v
                    })
                    .collect();
                let got = folded(&x[1000..], hz);
                plain = if got > plain.0 { (got, r) } else { plain };
            }
            println!(
                "{shape:?} at {hz}: {:.1} dB at {:.1} to 1; a plain reset, {:.1} at {:.1}",
                worst.0, worst.1, plain.0, plain.1
            );
            assert!(plain.0 > worst.0 + 20.0);
            if worst.0 > was + 1.0 {
                wrong.push((shape, hz, worst));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

/// `Osc` isn't late, and `Synced` is by what it says: in step with its master, its slave's own wave.
#[test]
fn its_facts_hold() {
    use dsp_control::{Aliasing, Facts, Mark, Memory};
    let step = 0.0123;
    let (mut master, mut slave, mut synced) = (Osc::new(0.0), Osc::new(0.0), Synced::new(0.0));
    let (mut own, mut late) = (Vec::new(), Vec::new());
    for _ in 0..4_000 {
        master.next(Shape::Sine, step);
        own.push(slave.next(Shape::Sine, step));
        late.push(synced.next(Shape::Sine, step, master.wrapped()));
    }
    let off = |by: usize| own.iter().zip(&late[by..]).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
    assert!(off(Synced::FACTS.latency) < 1e-9, "{:e}", off(Synced::FACTS.latency));
    assert!(off(0) > 0.01 && own[1] == libm::sin(std::f64::consts::TAU * step), "and the slave isn't");
    for shape in SHAPES {
        let f = Osc::facts(shape);
        println!("{shape:?}: {f:?}");
        assert_eq!((f.latency, f.memory, f.mark), (0, Memory::FromStart, Mark::Off));
        assert_eq!(f.aliasing == Aliasing::None, shape == Shape::Sine);
    }
    println!("synced: {:?}", Synced::FACTS);
    assert_eq!(Synced::FACTS, Facts { latency: 1, ..Osc::facts(Shape::Triangle) });
}
