use super::*;
use analyze_testkit::measure::tone;
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::{noise, sine};

impl rigs::Unit for Tilt {
    fn process(&mut self, x: &mut [f64]) {
        Tilt::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Tilt::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

fn with(slope: f64, part: Side) -> Settings {
    Settings { on: true, slope, part }
}

fn unit(rate: u32, s: &Settings) -> Tilt {
    let mut u = Tilt::new(f64::from(rate));
    u.set(s);
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("tilt", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        let v = c.clamp(f64::MAX);
        assert!(s.set_by_id(c.id, f64::MAX) && s.get(c.id) == Some(v), "{}", c.id);
    }
    assert!(!s.set_by_id("tilt", 1.0) && s.get("tilt").is_none());
}

/// Rounded to `f32` a sample at a time, it's what the tilt has always given, to the bit.
#[test]
fn it_is_the_tilt() {
    let round = |x: Vec<f64>| x.into_iter().map(|v| f64::from(v as f32)).collect::<Vec<f64>>();
    let x = round(noise(20_000, 1.0, 3));
    for rate in [44_100, 48_000, 96_000] {
        for (slope, part) in [(-6.0, Side::All), (2.5, Side::All), (-1.5, Side::Above)] {
            let pivot = PIVOT_HZ / f64::from(rate);
            let mut was = if part == Side::All { Part::new(slope, pivot) } else { Part::above(slope, pivot) };
            let mut l: Vec<f32> = x.iter().map(|v| *v as f32).collect();
            let mut r = l.clone();
            was.run(&mut l, &mut r);
            let mut y = x.clone();
            unit(rate, &with(slope, part)).process(&mut y);
            assert!(same(&round(y), &l.iter().map(|v| f64::from(*v)).collect::<Vec<_>>()), "{rate} {slope}");
        }
    }
}

/// So many dB an octave from 1 kHz up, and as many the other way below it, or none.
#[test]
fn it_slopes_as_it_says() {
    let n = 48_000;
    for slope in [-6.0, -1.5, 3.0] {
        for part in [Side::All, Side::Above] {
            let gain = |hz: f64| {
                let x = sine(hz, 0.5, 2 * n, 48_000);
                let mut y = x.clone();
                unit(48_000, &with(slope, part)).process(&mut y);
                20.0 * libm::log10(tone(&y, hz, 48_000, n, n).0 / tone(&x, hz, 48_000, n, n).0)
            };
            // Over the middle of what's tilted, where its header says it's within a dB.
            let up = gain(8_000.0) - gain(2_000.0);
            assert!((up - 2.0 * slope).abs() < 1.0, "{slope} {part:?}: {up}");
            // The bottom goes the other way, or, well under 1 kHz, is left as it is.
            let (down, want) = match part {
                Side::All => (gain(250.0) - gain(1_000.0), -2.0 * slope),
                Side::Above => (gain(125.0), 0.0),
            };
            assert!((down - want).abs() < 1.0, "{slope} {part:?}: {down}");
        }
    }
}

#[test]
fn out_it_is_the_input_and_any_size_of_block_is_the_same() {
    let (l, r) = (noise(16_384, 1.0, 1), noise(16_384, 1.0, 2));
    let mut y = l.clone();
    unit(48_000, &Settings { on: false, ..with(-6.0, Side::All) }).process(&mut y);
    assert!(same(&y, &l));
    let moves = [
        with(-3.0, Side::All),
        with(5.0, Side::Above),
        Settings { on: false, ..with(5.0, Side::Above) },
        with(0.0, Side::All),
    ];
    let apply = |u: &mut Tilt, at: usize| {
        if at.is_multiple_of(1024) {
            u.set(&moves[at / 1024 % moves.len()]);
        }
    };
    rigs::blocks(|| Tilt::new(48_000.0), apply, &l, &r);
}

#[test]
fn the_response_is_what_it_does() {
    use std::f64::consts::PI;
    let (rate, n) = (48_000, 24_000);
    for part in [Side::All, Side::Above] {
        let unit = unit(rate, &with(-4.0, part));
        for hz in [200.0, 2_000.0, 9_000.0] {
            let x = sine(hz, 1.0, 2 * n, rate);
            let mut y = x.clone();
            unit.clone().process(&mut y);
            let ((a, was), (b, is)) = (tone(&x, hz, rate, n, n), tone(&y, hz, rate, n, n));
            let (gain, phase) = response(&unit.parts[part as usize], hz / f64::from(rate));
            let turn = (is - was - phase + PI).rem_euclid(2.0 * PI) - PI;
            assert!((b / a - gain).abs() < 1e-6 && turn.abs() < 1e-6, "{part:?} {hz}: {turn}");
        }
    }
}

#[test]
fn its_facts_hold() {
    let out = Settings { on: false, ..with(-6.0, Side::All) };
    assert_eq!(unit(48_000, &out).facts(), Facts::THROUGH);
    let mut passed = 0;
    let all = [44_100, 48_000, 96_000].into_iter().flat_map(|rate| {
        [-6.0, -1.5, 0.0, 6.0]
            .into_iter()
            .flat_map(move |s| [Side::All, Side::Above].map(|p| (rate, with(s, p))))
    });
    for (rate, s) in all {
        passed += u32::from(unit(rate, &s).facts().mark == Mark::Passes);
        analyze_probe::facts_hold(|| unit(rate, &s), rate).unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
    }
    assert!((8..20).contains(&passed), "{passed} of 24 let the mark by: too few to check it by, or too many");
}

#[test]
fn a_held_key_glides() {
    let base = with(-2.0, Side::All);
    for (id, path) in
        [("in", vec![0.0, 1.0]), ("part", vec![0.0, 1.0]), ("slope", rigs::grid(controls(), "slope"))]
    {
        let at = |v| {
            let mut s = base;
            assert!(s.set_by_id(id, v));
            s
        };
        rigs::held_key_between(
            || unit(48_000, &base),
            |u, v| u.set(&at(v)),
            |u, v| assert!(u.settled() && u.settings() == at(v), "{id}"),
            48_000,
            &path,
            &[],
            id,
        );
    }
}
