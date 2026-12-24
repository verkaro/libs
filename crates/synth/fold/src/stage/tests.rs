//! Step S10's checks of the stage (`BRIEF-lunchbox-libs.md`).

use super::*;
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::noise;
use dsp_control::Channels;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

impl rigs::Unit for Folder {
    fn process(&mut self, x: &mut [f64]) {
        Folder::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Folder::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

fn unit(rate: u32, s: &Settings) -> Folder {
    let mut u = Folder::new(f64::from(rate));
    u.set(s);
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("fold", controls()).unwrap(), [""; 0]);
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
    let apply = |u: &mut Folder, at: usize| {
        if at.is_multiple_of(1024) {
            u.set(&moves[at / 1024 % moves.len()]);
        }
    };
    rigs::blocks(|| Folder::new(48_000.0), apply, &l, &r);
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
    let after = |u: &Folder, v: f64| assert!(u.settled() && u.settings() == at(v), "{id}");
    rigs::held_key_between(|| unit(48_000, base), |u, v| u.set(&at(v)), after, 48_000, path, between, id);
}

/// Held to its facts at a rate, and printed.
fn facts(rate: u32, s: &Settings) -> Facts {
    let f = unit(rate, s).facts();
    println!("{rate}: {s:?}: {f:?}");
    analyze_probe::facts_hold(|| unit(rate, s), rate).unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
    f
}

fn with(curve: Curve, gain: f64, bias: f64) -> Settings {
    Settings { on: true, curve, gain, bias }
}

#[test]
fn it_gives_the_parts_own_bits() {
    let x = noise(20_000, 1.0, 5);
    for curve in CURVES {
        for (gain, bias) in [(1.0, 0.0), (4.0, 0.3), (10.0, -1.0)] {
            let mut fold = Fold::new(curve);
            let want: Vec<f64> = x.iter().map(|&v| fold.run(v, gain, bias)).collect();
            for rate in RATES {
                let mut y = x.clone();
                unit(rate, &with(curve, gain, bias)).process(&mut y);
                assert!(same(&y, &want), "{curve:?}, {gain}, {bias}");
            }
        }
    }
}

/// A curve crossed to and settled is as if it had been that one all along.
#[test]
fn a_change_of_curve_goes_on_from_where_it_was() {
    let x = noise(4_096, 1.0, 7);
    let (mut u, mut y) = (unit(48_000, &with(Curve::Tri, 5.0, 0.2)), x.clone());
    u.process(&mut y[..1_024]);
    u.set(&with(Curve::Sine, 5.0, 0.2));
    u.process(&mut y[1_024..]);
    let mut want = x.clone();
    unit(48_000, &with(Curve::Sine, 5.0, 0.2)).process(&mut want);
    assert!(u.settled() && same(&y[1_024 + 480..], &want[1_024 + 480..]));
}

#[test]
fn any_size_of_block_is_the_same() {
    let last = with(Curve::Tri, 0.0, 0.0);
    any_block(&[
        with(Curve::Sine, 3.0, 0.5),
        with(Curve::Tri, 10.0, -1.0),
        Settings { on: false, ..last },
        last,
    ]);
}

#[test]
fn its_facts_hold() {
    let out = Settings { on: false, ..Settings::default() };
    assert_eq!(unit(48_000, &out).facts(), Facts::THROUGH);
    // Half a sample late is said as none, and one of tail.
    let whole = Facts {
        channels: Channels::Either,
        live_safe: true,
        latency: 0,
        tail: 1,
        memory: Memory::Short(1),
        mark: Mark::Above(0.0),
        aliasing: Aliasing::Effect,
    };
    assert_eq!(facts(48_000, &Settings::default()), whole);
    for curve in CURVES {
        for (gain, bias) in [(0.0, 0.0), (0.05, 0.0), (3.0, 0.7), (9.9, 0.0), (10.0, 0.5), (1.0, 1.0)] {
            let f = facts(44_100, &with(curve, gain, bias));
            assert_eq!(f.mark == Mark::Off, gain == 0.0 || bias == 1.0);
        }
    }
    assert_eq!(
        facts(96_000, &with(Curve::Tri, 2.0, 0.5)).mark,
        Mark::Above(core_units::gain_to_db_floored(0.25))
    );
}

#[test]
fn every_output_is_finite() {
    for curve in CURVES {
        rigs::finite(|| unit(48_000, &with(curve, 10.0, 1.0)), 48_000);
    }
}

#[test]
fn a_held_key_glides() {
    for curve in CURVES {
        let base = with(curve, 3.0, 0.2);
        held(&base, "in", &[0.0, 1.0], &[]);
        held(&base, "curve", &[0.0, 1.0], &[]);
        let gains: Vec<f64> = (0..20).map(|k| 0.5 * f64::from(k)).collect();
        held(&base, "gain", &rigs::grid(controls(), "gain"), &gains);
        let biases: Vec<f64> = (-9..10).map(|k| 0.1 * f64::from(k)).collect();
        // A round fold is so clean that the bias's own moving is over it, by a dB, which the rig's 3 dB are
        // for: from the steepest, 0, to the brightest.
        let path = rigs::grid(controls(), "bias");
        if curve == Curve::Tri {
            held(&base, "bias", &path, &biases);
        } else {
            held(&base, "bias", &path.into_iter().filter(|b| *b >= 0.0).collect::<Vec<_>>(), &[]);
        }
    }
}
