//! The specs in `specs/`, run in-process (`BRIEF-futz-crush.md`, step C4).
//!
//! Each is a spec of assay's, whole, its unit set by its heading (`analyze_probe::Dials`). Each is shown to be
//! checking: on copies set a little wrong, and on crushers that are wrong the ways one is easily written: edges on the
//! host's own samples, a rounding that cuts off, a dither drawn from one running count.
//!
//! **By hand still,** in `tests`: the loudest line of the host's grid, looked for and not named, there being no
//! measure for it; every half dB of the phone laws; every sample on a level; what moves when a control does; and a
//! part begun where the whole's was, since a spec plays every sound from its first sample.

use super::*;
use analyze_probe::{Dials, Plan, run};
use analyze_testkit::rigs;

const DIALS: Dials<Settings> = Dials { unit: "crush", controls: CONTROLS, put: Settings::set_by_id };

fn unit(rate: u32, s: &Settings) -> Crush {
    let mut u = Crush::new(f64::from(rate));
    u.set(s);
    u
}

/// The round trip, and then a crusher of the plainest sort, a block of one side and then of the other: `each` is
/// handed the side, the sample's number and the sample.
struct Plain<F> {
    trip: Crush,
    n: u64,
    each: F,
}

impl<F: FnMut(usize, u64, f64) -> f64> Plain<F> {
    fn new(rate: u32, each: F) -> Plain<F> {
        Plain { trip: unit(rate, &Settings { hold: false, law: None, ..Settings::default() }), n: 0, each }
    }

    fn then(&mut self, sides: &mut [&mut [f64]]) {
        for (c, x) in sides.iter_mut().enumerate() {
            for (k, v) in x.iter_mut().enumerate() {
                *v = (self.each)(c, self.n + k as u64, *v);
            }
        }
        self.n += sides[0].len() as u64;
    }
}

impl<F: FnMut(usize, u64, f64) -> f64> rigs::Unit for Plain<F> {
    fn process(&mut self, x: &mut [f64]) {
        self.trip.process(x);
        self.then(&mut [x]);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.trip.process2(l, r);
        self.then(&mut [l, r]);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// The spec passes, at each of `rates`. A copy with one control set wrong doesn't, by the check named beside it: only
/// that check is run on it, the rest saying nothing of it.
fn holds((plan, s): &(Plan, Settings), rates: &[u32], wrong: &[(&str, &str, &str)]) {
    for &rate in rates {
        let report = run(&Plan { rate, ..plan.clone() }, || unit(rate, s));
        report.outcomes.iter().for_each(|o| println!("{} at {rate}: {}", report.name, o.line()));
        report.must_pass();
    }
    for (id, words, by) in wrong {
        let wrong = DIALS.with(*s, id, words).unwrap();
        run(&plan.only(by), || unit(plan.rate, &wrong)).must_fail(by);
    }
}

macro_rules! specs {
    ($($name:ident $file:literal $rates:tt [$($id:literal $words:literal $by:literal)*])*) => {
        /// Each spec that's run.
        const RUN: &[&str] = &[$($file,)*];

        fn read(name: &str) -> (Plan, Settings) {
            let text = match name {
                $($file => include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/specs/", $file, ".toml")),)*
                _ => panic!("there's no {name}"),
            };
            DIALS.spec(text).unwrap()
        }

        $(#[test]
        fn $name() {
            holds(&read($file), &$rates, &[$(($id, $words, $by),)*]);
        })*
    };
}

// The rounding doesn't know the rate; the hold does.
specs! {
    as_it_comes "as-it-comes" [48_000] ["rate" "7.9 kHz" "product" "output" "0.5 dB" "product"]
    hold_8k "hold-8k" [48_000, 96_000] ["rate" "7.99 kHz" "product" "mix" "98 %" "product"]
    hold_8k_in_44k1 "hold-8k-in-44k1" [44_100] ["rate" "7.99 kHz" "product"]
    hold_11k "hold-11k" [44_100, 48_000] ["rate" "11 kHz" "product"]
    hold_alias "hold-alias" [44_100, 48_000, 96_000] ["hold" "off" "product"]
    bits_6 "bits-6" [48_000] ["bits" "7" "bits" "dither" "tpdf" "bits"]
    bits_8 "bits-8" [48_000] ["bits" "7" "bits" "dither" "tpdf" "bits"]
    bits_16 "bits-16" [48_000] ["bits" "15" "bits" "dither" "tpdf" "bits"]
    bits_4_tpdf "bits-4-tpdf" [48_000] ["bits" "5" "bits" "dither" "off" "self_noise"]
    bits_8_tpdf "bits-8-tpdf" [48_000] ["bits" "7" "bits" "dither" "off" "self_noise"]
    bits_12_tpdf "bits-12-tpdf" [48_000] ["bits" "11" "bits" "dither" "off" "self_noise"]
    bits_16_tpdf "bits-16-tpdf" [48_000] ["bits" "15" "bits" "dither" "off" "self_noise"]
    mu_law "mu-law" [48_000] ["bits" "7" "thd_n" "law" "linear" "thd_n"]
    a_law "a-law" [48_000] ["bits" "7" "thd_n" "law" "mu-law" "thd_n"]
}

#[test]
fn none_is_left_out() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/specs");
    assert_eq!(analyze_probe::not_run(dir, RUN).unwrap(), [""; 0]);
}

/// A value taken at the first sample on or after its instant, and held from there: the host's own grid is heard.
#[test]
fn edges_on_the_hosts_grid_are_found() {
    let (plan, s) = read("hold-8k-in-44k1");
    let rate = f64::from(plan.rate);
    let report = run(&plan, || {
        let mut held = [(None, 0.0); 2];
        Plain::new(plan.rate, move |c, n, v| {
            let k = Place::default().after(n, s.rate, rate).k;
            if held[c].0 != Some(k) {
                held[c] = (Some(k), v);
            }
            held[c].1
        })
    });
    // Every line of the host's that the spec names, and not the images, which are nearly right.
    assert_eq!(report.not_passed(), ["product"; 6]);
    report.must_fail("product");
}

/// The same crusher rounding as it should passes. Cut off towards zero it has a bit fewer. Cut off downwards it's as
/// fine as it was, and still the same both ways up but for half a step: that's DC.
#[test]
fn a_rounding_that_cuts_off_is_found() {
    let (plan, _) = read("bits-8");
    let steps = quantize::steps(8);
    let by =
        |cut: fn(f64) -> f64| run(&plan, || Plain::new(plan.rate, move |_, _, v| cut(v * steps) / steps));
    by(libm::round).must_pass();
    by(libm::trunc).must_fail("bits");
    by(libm::floor).must_fail("dc");
}

/// One count of draws for both sides, each side's block rounded in turn: what a side gets goes by the size of the block.
/// By the sample's number, the same crusher passes.
#[test]
fn a_dither_from_a_running_count_is_found() {
    let (plan, _) = read("bits-8-tpdf");
    let rounded =
        |v: f64, c: usize, k: u64| quantize::quantize(Law::Linear, 8, v, quantize::dither(0, c as u64, k));
    run(&plan, || Plain::new(plan.rate, move |c, n, v| rounded(v, c, n))).must_pass();
    let counted = || {
        let mut drawn = 0;
        Plain::new(plan.rate, move |_, _, v| {
            drawn += 1;
            rounded(v, 0, drawn)
        })
    };
    run(&plan, counted).must_fail("blocks");
}
