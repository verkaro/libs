//! Step S10's checks of the filter's stage (`BRIEF-lunchbox-libs.md`).

use super::*;
use analyze_testkit::measure::tone;
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::{noise, sine};
use dsp_control::Channels;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

impl rigs::Unit for Filter {
    fn process(&mut self, x: &mut [f64]) {
        Filter::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Filter::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

fn with(pass: Way, cutoff: f64, q: f64) -> Settings {
    Settings { on: true, pass, cutoff, q }
}

fn unit(rate: u32, s: &Settings) -> Filter {
    let mut u = Filter::new(f64::from(rate));
    u.set(s);
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("filter", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    assert_eq!(s, with(Way::Low, 1_000.0, std::f64::consts::FRAC_1_SQRT_2));
    for c in controls() {
        let v = c.clamp(f64::MAX);
        assert!(s.set_by_id(c.id, f64::MAX) && s.get(c.id) == Some(v), "{}", c.id);
    }
    assert!(!s.set_by_id("freq", 1.0));
}

#[test]
fn it_gives_the_parts_own_bits() {
    let x = noise(20_000, 1.0, 5);
    for rate in RATES {
        for pass in Way::ALL {
            for (cutoff, q) in [(80.0, 0.5), (1_000.0, 0.707), (15_000.0, 12.0)] {
                let c = Coef::new(libm::tan(PI * cutoff / f64::from(rate)), 1.0 / q);
                let mut svf = Svf::new();
                let want: Vec<f64> = x.iter().map(|&v| pass.of(&svf.run(&c, v))).collect();
                let mut y = x.clone();
                unit(rate, &with(pass, cutoff, q)).process(&mut y);
                assert!(same(&y, &want), "{pass:?} at {cutoff}, {q}, {rate}");
            }
        }
    }
}

#[test]
fn out_it_is_the_input_and_any_size_of_block_is_the_same() {
    let (l, r) = (noise(16_384, 1.0, 1), noise(16_384, 1.0, 2));
    let mut y = l.clone();
    unit(48_000, &Settings { on: false, ..Settings::default() }).process(&mut y);
    assert!(same(&y, &l));
    let moves = [
        with(Way::Low, 300.0, 4.0),
        with(Way::Notch, 5_000.0, 0.6),
        Settings { on: false, ..with(Way::Notch, 5_000.0, 0.6) },
        with(Way::Band, 60.0, 20.0),
    ];
    let apply = |u: &mut Filter, at: usize| {
        if at.is_multiple_of(1024) {
            u.set(&moves[at / 1024 % moves.len()]);
        }
    };
    rigs::blocks(|| Filter::new(48_000.0), apply, &l, &r);
}

/// What `response` says is what a tone comes out at, gain and phase.
#[test]
fn the_response_is_what_it_does() {
    let (rate, n) = (48_000, 24_000);
    for pass in Way::ALL {
        for hz in [200.0, 2_000.0, 9_000.0] {
            let x = sine(hz, 1.0, 2 * n, rate);
            let mut y = x.clone();
            unit(rate, &with(pass, 1_500.0, 1.7)).process(&mut y);
            let ((a, was), (b, is)) = (tone(&x, hz, rate, n, n), tone(&y, hz, rate, n, n));
            let c = coef(1_500.0, 1.0 / 1.7, f64::from(rate));
            let (gain, phase) = response(&c, pass, hz, f64::from(rate));
            let turn = (is - was - phase + PI).rem_euclid(2.0 * PI) - PI;
            assert!(
                (b / a - gain).abs() < 1e-6 && turn.abs() < 1e-6,
                "{pass:?} {hz}: {} {gain}, {turn}",
                b / a
            );
        }
    }
}

#[test]
fn its_facts_hold() {
    let mut u = Filter::new(48_000.0);
    assert_eq!(u.facts().latency, 0);
    assert_eq!((u.facts().channels, u.facts().aliasing), (Channels::Either, Aliasing::None));
    u.set(&Settings { on: false, ..Settings::default() });
    assert_eq!(u.facts(), Facts::THROUGH);
    let mut passed = 0;
    for (rate, cutoff, q) in [
        (44_100, 60.0, 0.5),
        (48_000, 30.0, 0.707),
        (48_000, 1_000.0, 0.5),
        (48_000, 400.0, 50.0),
        (48_000, 20_000.0, 0.707),
        (96_000, 15_000.0, 8.0),
        (96_000, 20_000.0, 0.707),
    ] {
        for pass in Way::ALL {
            let s = with(pass, cutoff, q);
            let f = unit(rate, &s).facts();
            passed += u32::from(f.mark == Mark::Passes);
            println!("{rate}: {s:?}: {f:?}");
            analyze_probe::facts_hold(|| unit(rate, &s), rate)
                .unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
        }
    }
    assert!((8..20).contains(&passed), "{passed} of 28 let the mark by: too few to check it by, or too many");
}

#[test]
fn every_output_is_finite() {
    for (rate, pass) in [(44_100, Way::Low), (48_000, Way::High), (96_000, Way::Band), (8_000, Way::Low)] {
        rigs::finite(|| unit(rate, &with(pass, 20_000.0, 50.0)), rate);
    }
}

#[test]
fn a_held_key_glides() {
    let paths = [
        ("in", vec![0.0, 1.0]),
        ("pass", vec![0.0, 1.0, 2.0, 3.0, 2.0, 1.0]),
        ("cutoff", rigs::grid(controls(), "cutoff")),
        ("q", rigs::grid(controls(), "q").into_iter().filter(|q| *q <= 8.0).collect()),
    ];
    let base = with(Way::Low, 500.0, 1.0);
    for (id, path) in paths {
        let at = |v| {
            let mut s = base;
            assert!(s.set_by_id(id, v));
            s
        };
        let settled = |u: &Filter, v: f64| assert!(u.settled() && u.settings() == at(v), "{id}");
        // The loudest place on the way is where the cutoff meets the tone.
        let between = if id == "cutoff" { vec![700.0, 1_000.0, 1_400.0] } else { vec![] };
        rigs::held_key_between(
            || unit(48_000, &base),
            |u, v| u.set(&at(v)),
            settled,
            48_000,
            &path,
            &between,
            id,
        );
    }
}

/// Past what `most` says, a cutoff does nothing more: the same bits. A little under it, it does.
#[test]
fn the_cutoff_stops_where_it_says() {
    use dsp_control::Stage;
    let x = noise(4_096, 0.3, 5);
    // Slow enough that both filters stop short of their 20 kHz.
    for rate in [22_050, 32_000] {
        let most = <Filter as Stage>::most(f64::from(rate), "cutoff").unwrap();
        let at = |cutoff: f64| {
            let mut y = x.clone();
            unit(rate, &Settings { cutoff, ..Settings::default() }).process(&mut y);
            y
        };
        assert!(most < 20_000.0);
        assert!(same(&at(most), &at(20_000.0)), "{rate}");
        assert!(!same(&at(most), &at(0.99 * most)), "{rate}");
    }
    assert_eq!(<Filter as Stage>::most(48_000.0, "in"), None);
}
