//! The specs in `specs/`, run in-process (`BRIEF-futz-drive.md`, step D5).
//!
//! Each is a spec of assay's, whole, its unit set by its heading (`analyze_probe::Dials`). Each is shown to be
//! checking: on copies set a little wrong, on one that clicks, and on the curve written out with something left
//! out of it, the averaging or the DC blocker. Eight times the rate takes its time, so the wrong ones are run only with
//! `FAMILY_SLOW` set.
//!
//! **By hand still,** in `tests`: what folds at every 100 Hz and at the other rates, the distortion rising with level,
//! the level never going up, what moves when a control does, and how late it is.

use super::*;
use analyze_probe::{Dials, Plan, run};
use analyze_testkit::rigs::{self, Broken, Fault};

const DIALS: Dials<Settings> = Dials { unit: "drive", controls: CONTROLS, put: Settings::set_by_id };

fn unit(rate: u32, s: &Settings) -> Drive {
    let mut u = Drive::new(f64::from(rate));
    u.set(s);
    u
}

/// The method written out, for a part of it to be left out.
struct Plain {
    k: f64,
    bend: Bend,
    /// Whether each sample is the curve's average from the last one, or only the curve there.
    averaged: bool,
    hp: Option<First>,
    sides: [Side; 2],
}

#[derive(Clone, Copy, Default)]
struct Side {
    over: Over,
    back: Back,
    last: f64,
    was: [f64; 2],
}

impl Plain {
    fn new(rate: u32, s: &Settings) -> Plain {
        let hp = (s.voicing == Voicing::Lopsided)
            .then(|| First::highpass(HIGHPASS, f64::from(rate) * OVER as f64));
        Plain { k: db_to_gain(s.drive), bend: s.bend(), averaged: true, hp, sides: Default::default() }
    }

    fn side(&mut self, c: usize, x: &mut [f64]) {
        let s = &mut self.sides[c];
        for v in x {
            let mut w = s.over.eight(*v);
            for w in &mut w {
                let u = *w;
                *w = if self.averaged {
                    self.bend.average(self.k, s.last, None, u).0
                } else {
                    self.bend.f(self.k, u)
                };
                s.last = u;
                if let Some(h) = &self.hp {
                    let y = h.b0 * *w + h.b1 * s.was[0] - h.a1 * s.was[1];
                    s.was = [*w, y];
                    *w = y;
                }
            }
            *v = s.back.one(w);
        }
    }
}

impl rigs::Unit for Plain {
    fn process(&mut self, x: &mut [f64]) {
        self.side(0, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.side(0, l);
        self.side(1, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// Whether the wrong copies are run.
fn slow() -> bool {
    let on = std::env::var_os("FAMILY_SLOW").is_some();
    if !on {
        eprintln!("the wrong ones skipped: slow, set FAMILY_SLOW=1 to run them");
    }
    on
}

/// The spec passes. A copy with one control set wrong doesn't, by the check named beside it, and nor does one that
/// clicks. Only that check is run on a wrong one: the rest say nothing of it.
fn holds((plan, s): &(Plan, Settings), wrong: &[(&str, &str, &str)]) {
    let report = run(plan, || unit(plan.rate, s));
    report.outcomes.iter().for_each(|o| println!("{}: {}", report.name, o.line()));
    report.must_pass();
    if !slow() {
        return;
    }
    for (id, words, by) in wrong {
        let wrong = DIALS.with(*s, id, words).unwrap();
        run(&plan.only(by), || unit(plan.rate, &wrong)).must_fail(by);
    }
    run(&plan.only("clicks"), || Broken::new(unit(plan.rate, s), Fault::Click)).must_fail("clicks");
}

macro_rules! specs {
    ($($name:ident $file:literal [$($id:literal $words:literal $by:literal)*])*) => {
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
            holds(&read($file), &[$(($id, $words, $by),)*]);
        })*
    };
}

specs! {
    as_it_comes "as-it-comes" ["output" "0.5 dB" "gain" "voicing" "lopsided" "even_odd"]
    soft "soft" ["drive" "20.5 dB" "harmonic"]
    lopsided "lopsided" ["bias" "0.47" "harmonic" "drive" "22 dB" "hysteresis"]
    hard "hard" ["drive" "20.5 dB" "gain" "voicing" "soft" "thd"]
    fold "fold" ["voicing" "soft" "thd"]
    fold_curve "fold-curve" ["drive" "6.5 dB" "transfer" "voicing" "hard" "transfer"]
    soft_24 "soft-24" ["drive" "26 dB" "aliasing"]
    lopsided_24 "lopsided-24" ["drive" "26 dB" "aliasing"]
    hard_24 "hard-24" ["voicing" "fold" "aliasing"]
    fold_24 "fold-24" ["drive" "26 dB" "aliasing"]
}

#[test]
fn none_is_left_out() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/specs");
    assert_eq!(analyze_probe::not_run(dir, RUN).unwrap(), [""; 0]);
}

/// The method written out passes what the unit does, and doesn't with the averaging left out: at each tone and not
/// only at the worst.
#[test]
fn without_the_averaging_it_folds_too_much() {
    if !slow() {
        return;
    }
    for name in ["soft-24", "lopsided-24", "hard-24", "fold-24"] {
        let (plan, s) = read(name);
        let plan = plan.only("aliasing");
        run(&plan, || Plain::new(plan.rate, &s)).must_pass();
        let report = run(&plan, || Plain { averaged: false, ..Plain::new(plan.rate, &s) });
        assert_eq!(report.not_passed(), ["aliasing"; 3], "{name}");
        report.must_fail("aliasing");
    }
}

#[test]
fn without_the_blocker_there_is_dc() {
    if !slow() {
        return;
    }
    let (plan, s) = read("lopsided");
    let plan = plan.only("dc");
    run(&plan, || Plain::new(plan.rate, &s)).must_pass();
    let report = run(&plan, || Plain { hp: None, ..Plain::new(plan.rate, &s) });
    assert_eq!(report.not_passed(), ["dc"; 2]);
    report.must_fail("dc");
}

/// What can go wrong with any unit, each found by the check that's for it.
#[test]
fn each_fault_is_named() {
    if !slow() {
        return;
    }
    let (plan, s) = read("as-it-comes");
    for (fault, by) in
        [(Fault::Zipper, "blocks"), (Fault::Quiet, "finite"), (Fault::Dc, "dc"), (Fault::Folds, "aliasing")]
    {
        run(&plan.only(by), || Broken::new(unit(plan.rate, &s), fault)).must_fail(by);
    }
}
