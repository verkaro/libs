//! Step S10's checks of the stage (`BRIEF-lunchbox-libs.md`).

use super::*;
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::noise;
use dsp_control::Channels;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

impl rigs::Unit for Gate {
    fn process(&mut self, x: &mut [f64]) {
        Gate::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Gate::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

fn unit(rate: u32, s: &Settings) -> Gate {
    let mut u = Gate::new(f64::from(rate));
    u.set(s);
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("lpg", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        let v = c.clamp(f64::MAX);
        assert!(s.set_by_id(c.id, f64::MAX) && s.get(c.id) == Some(v), "{}", c.id);
    }
    assert!(!s.set_by_id("freq", 1.0));
}

/// Each of `moves` for 1,024 samples in turn, at any size of block; and out, the input.
fn any_block(moves: &[Settings]) {
    let (l, r) = (noise(16_384, 1.0, 1), noise(16_384, 1.0, 2));
    let apply = |u: &mut Gate, at: usize| {
        if at.is_multiple_of(1024) {
            u.set(&moves[at / 1024 % moves.len()]);
        }
    };
    rigs::blocks(|| Gate::new(48_000.0), apply, &l, &r);
    let mut y = l.clone();
    unit(48_000, &Settings { on: false, ..moves[0] }).process(&mut y);
    assert!(same(&y, &l), "out, it's the input");
}

fn held(base: &Settings, id: &str, path: &[f64], between: &[f64]) {
    let at = |v| {
        let mut s = *base;
        assert!(s.set_by_id(id, v));
        s
    };
    let after = |u: &Gate, v: f64| assert!(u.settled() && u.settings() == at(v), "{id}");
    rigs::held_key_between(|| unit(48_000, base), |u, v| u.set(&at(v)), after, 48_000, path, between, id);
}

/// Held to its facts at a rate, and printed.
fn facts(rate: u32, s: &Settings) -> Facts {
    let f = unit(rate, s).facts();
    println!("{rate}: {s:?}: {f:?}");
    analyze_probe::facts_hold(|| unit(rate, s), rate).unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
    f
}

fn with(mode: Mode, light: f64) -> Settings {
    Settings { mode, light, ..Settings::default() }
}

/// The part, its cell where a light has it.
fn part(rate: u32, light: f64) -> Lpg {
    let mut g = Lpg::new(f64::from(rate));
    g.cell.jump(light);
    g
}

#[test]
fn it_gives_the_parts_own_bits() {
    let x = noise(20_000, 1.0, 5);
    for rate in RATES {
        for mode in MODES {
            for light in [0.0, 0.05, 0.4, 1.0] {
                let mut gate = part(rate, light);
                let want: Vec<f64> = x.iter().map(|&v| gate.run(v, light, mode)).collect();
                let mut y = x.clone();
                unit(rate, &with(mode, light)).process(&mut y);
                assert!(same(&y, &want), "{mode:?} at {light}, {rate}");
            }
        }
    }
}

/// Turned down as it runs, it fades as the part does when its light goes out.
#[test]
fn a_light_put_out_is_a_struck_thing_dying_away() {
    let x = noise(40_000, 1.0, 6);
    let (mut u, mut gate, mut y) = (unit(48_000, &with(Mode::Both, 1.0)), part(48_000, 1.0), x.clone());
    u.process(&mut y[..1_000]);
    u.set(&with(Mode::Both, 0.0));
    u.process(&mut y[1_000..]);
    let light = |k: usize| if k < 1_000 { 1.0 } else { 0.0 };
    let want: Vec<f64> = x.iter().enumerate().map(|(k, &v)| gate.run(v, light(k), Mode::Both)).collect();
    assert!(same(&y, &want));
    assert!(y[1_100] != 0.0 && !u.settled(), "it doesn't stop at once");
}

/// A cell jumped to a light is where one lit by it for a minute has come to.
#[test]
fn a_jumped_cell_is_one_that_was_always_lit() {
    for light in [0.0, 0.1, 0.7, 1.0] {
        let (mut lit, mut jumped) = (crate::Vactrol::new(1_000.0), crate::Vactrol::new(1_000.0));
        (0..60_000).for_each(|_| {
            lit.next(light);
        });
        jumped.jump(light);
        for k in 0..500 {
            let (a, b) = (lit.next(0.0), jumped.next(0.0));
            assert!((a - b).abs() < 1e-9, "{light}, {k}: {a} {b}");
        }
    }
}

#[test]
fn any_size_of_block_is_the_same() {
    let last = with(Mode::Both, 0.9);
    any_block(&[
        with(Mode::Both, 0.2),
        with(Mode::Vca, 1.0),
        Settings { on: false, ..last },
        Settings { response: 3.0, short: -6.0, ..with(Mode::LowPass, 0.0) },
        last,
    ]);
}

#[test]
fn its_facts_hold() {
    let out = Settings { on: false, ..Settings::default() };
    assert_eq!(unit(48_000, &out).facts(), Facts::THROUGH);
    let f = facts(48_000, &Settings::default());
    assert_eq!((f.channels, f.latency, f.aliasing), (Channels::Either, 0, Aliasing::None));
    assert_eq!(f.mark, Mark::Passes, "wide open");
    for rate in RATES {
        for light in [0.0, 0.01, 0.3, 0.5, 1.0] {
            for mode in MODES {
                let f = facts(rate, &with(mode, light));
                assert!(light != 0.0 || (f.tail, f.mark) == (0, Mark::Off), "dark");
                assert!(light == 0.0 || mode != Mode::Vca || f == Facts::THROUGH, "a gain and no more");
            }
        }
    }
}

#[test]
fn every_output_is_finite() {
    for (rate, light) in [(44_100, 1.0), (96_000, 0.02), (8_000, 1.0)] {
        rigs::finite(|| unit(rate, &with(Mode::Both, light)), rate);
    }
}

#[test]
fn a_held_key_glides() {
    let base = with(Mode::Both, 0.4);
    held(&base, "in", &[0.0, 1.0], &[]);
    held(&base, "mode", &[0.0, 1.0, 2.0, 1.0], &[]);
    held(&base, "response", &rigs::grid(controls(), "response"), &[]);
    // The cell takes its time coming down, so it isn't asked to have settled.
    let set = |u: &mut Gate, v: f64| u.set(&with(Mode::Both, v));
    rigs::held_key(|| unit(48_000, &base), set, |_, _| (), 48_000, &rigs::grid(controls(), "light"), "light");
}
