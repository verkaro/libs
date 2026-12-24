//! The specs in `specs/`, run in-process (`BRIEF-futz-modulation.md`, step M7).
//!
//! Each is a spec of assay's, whole: its rate, its pack and what's expected. What its unit is set to is in its
//! heading as a recipe would have it, `# vibrato.depth = 30 cents`, and read from there: what it says is what's
//! run. Each is shown to be checking, on copies set a little wrong and on one that clicks.
//!
//! **By hand still,** in each unit's own tests, for want of a measure: up and down told apart in a vibrato, how late
//! one is, how far a flanger or a phaser sweeps, and a tremolo's lead. What a part of a file gives is
//! [`analyze_probe::facts_hold`]'s, which has a unit counting its LFO fail here by its name.

use analyze_probe::{Measure, Plan, Report, Verdict, facts_hold, run};
use analyze_testkit::rigs::{Broken, Fault, Unit};
use dsp_control::{Control, Memory, Stage};

use crate::testing::{RATES, Untold, unit};

/// Sets a control of an `S` by its id.
pub type Put<S> = fn(&mut S, &str, f64) -> bool;

/// `s`, with one of `list` set in words.
fn set<S>(s: &mut S, id: &str, words: &str, list: &[Control], put: Put<S>) {
    let c = dsp_control::find(list, id).unwrap_or_else(|| panic!("there's no {id}"));
    assert!(put(s, id, c.read(id, words).unwrap()));
}

/// A spec, and its unit's settings.
pub fn read<S: Default>(text: &str, unit: &str, list: &[Control], put: Put<S>) -> (Plan, S) {
    let (mut s, mut any) = (S::default(), false);
    for line in text.lines().map_while(|l| l.strip_prefix('#')) {
        let of = line.trim().strip_prefix(unit).and_then(|l| l.strip_prefix('.')?.split_once(" = "));
        if let Some((id, words)) = of {
            set(&mut s, id, words, list, put);
            any = true;
        }
    }
    assert!(any, "a spec says what its {unit} is set to");
    (Plan::from_toml(text).unwrap(), s)
}

macro_rules! spec {
    ($unit:ident, $file:literal) => {
        $crate::specs::read::<$crate::$unit::Settings>(
            include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/specs/", $file, ".toml")),
            stringify!($unit),
            $crate::$unit::controls(),
            $crate::$unit::Settings::set_by_id,
        )
    };
}
pub(crate) use spec;

/// Not only that it doesn't pass: a check that can't be trusted has found nothing.
pub fn fails(report: &Report, by: &str) {
    let failed = report.outcomes.iter().any(|o| o.name == by && o.verdict == Verdict::Fail);
    assert!(failed, "{}: not by its {by}, but {:?}", report.name, report.not_passed());
}

/// What a spec is true of besides its own rate.
#[derive(Clone, Copy, PartialEq)]
enum At {
    /// Every rate, and it moves.
    Every,
    /// Every rate, but for where the notches are, which the rate has a part in: held still.
    Count,
    /// Its own: held still.
    Own,
}

/// The spec passes. A copy with one control set wrong doesn't, by the check named beside it, and nor does one that
/// clicks. One that moves and isn't told where a part of a file starts isn't what its facts say.
fn holds<U>((plan, s): (Plan, U::Settings), at: At, wrong: &[(U::Settings, &str)])
where
    U: Stage + Unit,
{
    for rate in RATES.into_iter().filter(|r| at != At::Own || *r == plan.rate) {
        let mut here = Plan { rate, ..plan.clone() };
        if rate != plan.rate && at == At::Count {
            here.checks.retain(|c| c.measure != Measure::Response);
        }
        let report = run(&here, || unit::<U>(rate, &s));
        report.outcomes.iter().for_each(|o| println!("{} at {rate}: {}", report.name, o.line()));
        report.must_pass();
    }
    for (wrong, by) in wrong {
        let report = run(&plan, || unit::<U>(plan.rate, wrong));
        fails(&report, by);
    }
    let clicks = run(&plan, || Broken::new(unit::<U>(plan.rate, &s), Fault::Click));
    fails(&clicks, "clicks");
    if at == At::Every {
        assert_eq!(facts_hold(|| unit::<U>(plan.rate, &s), plan.rate), Ok(()));
        // The bucket brigades are never begun part way.
        if unit::<U>(plan.rate, &s).facts().memory != Memory::FromStart {
            let untold = facts_hold(|| Untold(unit::<U>(plan.rate, &s)), plan.rate).unwrap_err();
            assert!(untold.starts_with("a part begun"), "{untold}");
        }
    }
}

macro_rules! specs {
    ($($name:ident: $unit:ident $kind:ident $file:literal $at:ident [$($id:literal $words:literal $by:literal)*])*) => {
        /// Each spec that's run.
        const RUN: &[&str] = &[$($file,)*];

        $(#[test]
        fn $name() {
            let (plan, s) = spec!($unit, $file);
            let wrong = [$({
                let mut s = s;
                set(&mut s, $id, $words, crate::$unit::controls(), crate::$unit::Settings::set_by_id);
                (s, $by)
            },)*];
            holds::<crate::$unit::$kind>((plan, s), At::$at, &wrong);
        })*
    };
}

specs! {
    chorus: chorus Chorus "chorus" Every ["rate" "0.49 Hz" "vibrato_rate" "sweep" "3.2 ms" "vibrato_depth"]
    ensemble: ensemble Ensemble "ensemble" Every ["mix" "0 %" "side"]
    buckets: ensemble Ensemble "ensemble-bucket" Every ["mix" "0 %" "side"]
    vibrato: vibrato Vibrato "vibrato" Every
        ["rate" "5.6 Hz" "vibrato_rate" "depth" "31 cents" "vibrato_depth"]
    vibrato_triangle: vibrato Vibrato "vibrato-triangle" Every
        ["rate" "5.6 Hz" "vibrato_rate" "depth" "31 cents" "vibrato_depth"]
    tremolo: tremolo Tremolo "tremolo" Every ["rate" "5.1 Hz" "tremolo_rate" "depth" "52 %" "tremolo_depth"]
    tremolo_triangle: tremolo Tremolo "tremolo-triangle" Every
        ["rate" "2.05 Hz" "tremolo_rate" "depth" "53 %" "tremolo_depth"]
    tremolo_square: tremolo Tremolo "tremolo-square" Every
        ["rate" "19.5 Hz" "tremolo_rate" "depth" "52 %" "tremolo_depth"]
    // The dry left in, a thousandth of the power.
    ring: ring Ring "ring" Every ["mix" "99.9 %" "product" "carrier" "101 Hz" "product"]
    flanger: flanger Flanger "flanger" Own
        ["delay" "1.02 ms" "response" "feedback" "2 %" "response" "delay" "2 ms" "notches"]
    flanger_between: flanger Flanger "flanger-between" Own ["delay" "1.05 ms" "response"]
    flanger_feedback: flanger Flanger "flanger-feedback" Own
        ["feedback" "51 %" "response" "feedback" "60 %" "tail"]
    phaser_2: phaser Phaser "phaser-2" Count ["stages" "4" "notches"]
    phaser_4: phaser Phaser "phaser-4" Count ["stages" "2" "notches"]
    phaser_6: phaser Phaser "phaser-6" Count ["stages" "8" "notches"]
    phaser_8: phaser Phaser "phaser-8" Count ["stages" "6" "notches"]
    phaser_10: phaser Phaser "phaser-10" Count ["stages" "12" "notches"]
    phaser_12: phaser Phaser "phaser-12" Count ["stages" "10" "notches"]
    phaser_feedback: phaser Phaser "phaser-feedback" Own ["feedback" "89 %" "response"]
}

#[test]
fn none_is_left_out() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/specs");
    let mut there: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|f| f.unwrap().path().file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    let mut run = RUN.to_vec();
    there.sort();
    run.sort_unstable();
    assert_eq!(there, run);
}
