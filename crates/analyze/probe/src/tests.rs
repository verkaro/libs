//! The self-test, and what it doesn't cover: what can't be read, how a spec is, and the report.

use super::*;
use crate::self_test::{Table, comp, delay, each, hiss, nan_when_quiet, plan, vibrato};
use analyze_testkit::rigs::Unit;
use core_units::{db_to_gain as level, gain_to_db as db};

/// Every known answer at a rate, a test each so they run side by side.
fn self_tested(rate: u32) {
    let rows = self_test(rate);
    // What a measure says of its accuracy is what it's held to here.
    let first = |k: &Known| k.what.split([' ', ',']).next().unwrap().to_string();
    for m in PrintMeasure::ALL {
        assert!(rows.iter().any(|k| first(k) == m.name()), "{} isn't tried", m.name());
    }
    for k in &rows {
        let name = first(k);
        let of_print = || PrintMeasure::named(&name).map(PrintMeasure::accuracy);
        let accuracy = Measure::named(&name).map(Measure::accuracy).or_else(of_print);
        let (Some(accuracy), Some((_, tol))) = (accuracy, k.off) else { continue };
        let said: Vec<f64> = accuracy.split(' ').filter_map(|w| w.parse().ok()).collect();
        let most = said.into_iter().fold(0.0, f64::max);
        let want: f64 = k.want.split(' ').next().unwrap().parse().unwrap();
        let most = if accuracy.contains('%') {
            (most / 100.0 * want.abs()).max(if accuracy.contains("sample") {
                1000.0 / rate as f64
            } else {
                0.0
            })
        } else {
            most
        };
        assert!(tol <= most * (1.0 + 1e-6), "{} says {}, and is let off with {tol}", k.what, accuracy);
    }
    let wrong: Vec<String> = rows.iter().filter(|k| !k.ok).map(Known::line).collect();
    rows.iter().for_each(|k| eprintln!("{}", k.line()));
    assert!(wrong.is_empty(), "{} of {} are wrong:\n{}", wrong.len(), rows.len(), wrong.join("\n"));
}

#[test]
fn every_known_answer_at_44_100() {
    self_tested(44_100);
}

#[test]
fn every_known_answer_at_48_000() {
    self_tested(48_000);
}

#[test]
fn every_known_answer_at_96_000() {
    self_tested(96_000);
}

#[test]
fn a_wrong_answer_is_a_row_that_says_so() {
    let mut t = Table { rate: 48_000, rows: vec![] };
    let checks = [
        "gain | at_dbfs = -6 | value = -6, tol = 0.01",
        "response | | curve = [[100, -6.0206], [1000, -7]], tol = 0.01",
        "group_delay | at_hz = 1000 | max = -1",
        "linear | | holds = false",
        "tremolo_rate | | value = 2, tol = 1",
    ];
    t.read("a gain of a half", || each(|x, _| 0.5 * x), &checks);
    assert!(t.rows.iter().all(|k| !k.ok));
    let lines: Vec<String> = t.rows.iter().map(Known::line).collect();
    let of = "FAIL 48000 a gain of a half:";
    assert_eq!(
        lines,
        [
            format!("{of} gain (at_dbfs = -6): -6.020600 dB, wanted -6.000000 dB; off by 2.1e-2 of 1.0e-2"),
            format!("{of} response at 1000 Hz: -6.020600 dB, wanted -7.000000 dB; off by 9.8e-1 of 1.0e-2"),
            format!("{of} group_delay (at_hz = 1000): 0.000000 samples, wanted no more than -1 samples"),
            format!("{of} linear: true, wanted false"),
            format!("{of} tremolo_rate: nothing moves, wanted 2.000000 Hz"),
        ]
    );
}

fn passes<U: Unit>(rate: u32, make: impl Fn() -> U, checks: &[&str]) -> Report {
    let r = run(&plan(rate, checks), make);
    r.must_pass();
    r
}

/// The one check's outcome.
fn one<U: Unit>(rate: u32, make: impl Fn() -> U, check: &str) -> Outcome {
    run(&plan(rate, &[check]), make).outcomes.remove(0)
}

fn invalid<U: Unit>(make: impl Fn() -> U, check: &str, because: &str) {
    let o = one(48_000, make, check);
    assert_eq!(o.verdict, Verdict::Invalid, "{}", o.line());
    assert!(o.reason.as_ref().is_some_and(|r| r.contains(because)), "{}", o.line());
}

#[test]
fn a_part_of_a_sample_late_isnt_lined_up() {
    // The mean of the last sample and the one before it, a sample late: known, and between samples.
    let half = || {
        let (mut a, mut b) = (0.0, 0.0);
        each(move |x, _| {
            let y = 0.5 * (a + b);
            (b, a) = (a, x);
            y
        })
    };
    passes(48_000, half, &["latency | | value = 1.5, tol = 0.001"]);
    invalid(half, "hysteresis | | max = 1", "can't be lined up");
    passes(48_000, || delay(3), &["latency | | value = 3, tol = 0"]);
}

#[test]
fn an_impulse_is_refused_on_a_curve() {
    let square = || each(|x, _| x + 0.1 * x * x);
    let gain = "response | at_hz = 1000";
    invalid(square, &format!("{gain}, method = \"impulse\" | range = [-1, 1]"), "that's linear");
    invalid(square, "group_delay | at_hz = 1000 | range = [-1, 1]", "that's linear");
    // Unsaid, it's read a tone at a time, and says so.
    let r = passes(48_000, square, &[&format!("{gain} | value = 0, tol = 0.001")]);
    assert!(r.to_json().contains("\"method\": \"dft-whole-cycles\""));
}

#[test]
fn whats_folded_is_found_where_it_lands() {
    // x³ of 18,005 Hz is that and 54,015, which is 6,015 at 48 kHz, a third as loud; 18 kHz itself.
    let o = one(48_000, || each(|x, _| x * x * x), "aliasing | at_hz = 18000, at_dbfs = 0 | max = -100");
    assert_eq!(o.verdict, Verdict::Fail);
    assert!((o.value.unwrap() - db(1.0 / 3.0)).abs() < 0.001, "{}", o.line());
    assert!(o.line().contains("product_hz 6015, input_hz 18005, input_dbfs 0"), "{}", o.line());
    // 2 kHz's own folded harmonics would land on its true ones; this tone's don't.
    let clip = || each(|x: f64, _| x.clamp(-0.3, 0.3));
    let o = one(48_000, clip, "aliasing | at_hz = 2000, at_dbfs = 0 | max = -100");
    assert!(o.value.unwrap() > -60.0, "{}", o.line());
    let o = one(48_000, || each(|x, _| x * x * x), "aliasing | at_hz = 18000, below_hz = 6000 | max = -100");
    assert_eq!(o.verdict, Verdict::Pass, "{}", o.line());
}

#[test]
fn a_time_that_cant_be_read_is_said_to_be() {
    let burst = "| range = [0, 10000]";
    invalid(|| comp(48_000, 0.3, 1000.0), &format!("attack | {burst}"), "a longer loud_secs");
    invalid(|| comp(48_000, 0.0, 1000.0), &format!("attack | {burst}"), "quarter cycle");
    invalid(|| each(|x, _| x), &format!("release | {burst}"), "less than 0.1 dB");
    invalid(|| each(|x, _| x), "threshold | | range = [-80, 0]", "never bends");
    invalid(|| each(|x, _| x), "ratio | | range = [0, 80]", "never bends");
    // Squared in dB: no line under the knee to fit.
    invalid(|| each(|x, _| 9.0 * x.powi(3) + x), "ratio | | range = [0, 80]", "");
    let slow = "release | quiet_secs = 4, loud_secs = 3 | value = 300, tol_pct = 1";
    passes(48_000, || comp(48_000, 0.3, 1000.0), &[slow]);
}

#[test]
fn what_moves_has_no_one_latency_and_no_sweep() {
    let moved = || vibrato(48_000);
    invalid(moved, "response | at_hz = 1000, method = \"sweep\" | min = -100", "a sweep is for");
    invalid(moved, "hysteresis | | max = 1", "latency isn't steady");
    invalid(|| each(|x, _| x), "tremolo_rate | | range = [0, 100]", "nothing moves");
}

/// No click found is only worth something where one would have been.
#[test]
fn no_click_isnt_said_where_one_could_hide() {
    invalid(|| hiss(level(-20.0), 7), "clicks | | max = 0", "could be missed");
    passes(48_000, || hiss(level(-60.0), 7), &["clicks | | max = 0"]);
}

#[test]
fn a_reading_under_its_floor_passes_only_whats_over_the_floor() {
    // Hiss at −80 dBFS, a sine's level: about −117 in each 5 Hz bin.
    let noisy = || hiss(level(-80.0) / 2f64.sqrt(), 5);
    passes(
        48_000,
        noisy,
        &["self_noise | | value = -80, tol = 0.1", "harmonic | at_dbfs = 0, harmonic = 2 | max = -90"],
    );
    let o = one(48_000, noisy, "gain | at_dbfs = -150 | value = 0, tol = 0.1");
    assert_eq!(o.verdict, Verdict::Invalid, "{}", o.line());
    // Judged by the floor: known to be no higher than it, and no more than that.
    for (value, min, max, want) in [
        (-130.0, f64::NEG_INFINITY, -100.0, Verdict::Pass),
        (-130.0, f64::NEG_INFINITY, -125.0, Verdict::Invalid),
        (-130.0, -90.0, -80.0, Verdict::Fail),
        (-130.0, -140.0, -100.0, Verdict::Invalid),
        (-110.0, f64::NEG_INFINITY, -125.0, Verdict::Fail),
        (-110.0, -115.0, -105.0, Verdict::Pass),
    ] {
        assert_eq!(report::judge(value, Some(-120.0), min, max), want, "{value} in {min} to {max}");
    }
    assert_eq!(report::judge(0.0, None, 0.0, 0.0), Verdict::Pass);
}

#[test]
fn a_unit_that_wavers_is_told() {
    // Two fresh units that aren't alike.
    let made = std::cell::Cell::new(0.0);
    let wavers = || {
        made.set(made.get() + 1e-9);
        let a = made.get();
        each(move |x, _| x * (1.0 + a))
    };
    let r = run(&plan(48_000, &["deterministic | | holds = true"]), wavers);
    assert_eq!((r.exit_code(), r.ran().unwrap().gates.deterministic.ok), (1, false));
}

#[test]
fn a_unit_that_gives_no_number_is_named_for_what_did_it() {
    let r = run(
        &plan(48_000, &["finite | | holds = true", "gain | at_dbfs = -6 | value = 0, tol = 1"]),
        nan_when_quiet,
    );
    assert!(
        !r.ran().unwrap().gates.finite.ok && r.ran().unwrap().gates.finite.said.contains("−300 dBFS"),
        "{:?}",
        r.ran().unwrap().gates.finite
    );
    let verdicts: Vec<Verdict> = r.outcomes.iter().map(|o| o.verdict).collect();
    assert_eq!((verdicts, r.exit_code()), (vec![Verdict::Fail, Verdict::Invalid], 1));
    // Silence in, silence out: nothing to read, and no panic for it.
    for m in Measure::ALL.iter().filter(|m| !m.is_flag()) {
        let _ = run(&plan(48_000, &[&any(*m)]), || each(|_, _| 0.0)).to_json();
    }
}

/// Halves a sound that's mostly highs, whatever its level: a de-esser's kind of thing. White noise and
/// louder white noise are nothing to it.
#[test]
fn a_unit_that_moves_by_a_sounds_colour_isnt_linear() {
    let colour = || {
        each({
            let (mut last, mut high, mut all) = (0.0, 0.0, 1e-30);
            move |x: f64, _| {
                high += 0.001 * ((x - last) * (x - last) - high);
                all += 0.001 * (x * x - all);
                last = x;
                if high > 2.7 * all { 0.5 * x } else { x }
            }
        })
    };
    invalid(colour, "response | at_hz = 1000, method = \"impulse\" | min = -100", "that's linear");
    // So it's read a tone at a time, and the highs are down.
    let c = "response | | curve = [[1000, 0], [18000, -6.0206]], tol = 0.001";
    passes(48_000, colour, &["linear | | holds = false", c]);
    invalid(|| each(|x, _| x), "response | at_hz = 20, method = \"sweep\" | min = -100", "40 Hz to 16 kHz");
}

/// The least a check of `m` can say.
fn any(m: Measure) -> String {
    let keys = match m.info().axis {
        _ if m == Measure::Harmonic => "at_dbfs = -6, harmonic = 2",
        Some(spec::Axis::Dbfs) => "at_dbfs = -6",
        Some(spec::Axis::Hz) => "at_hz = 1000",
        _ => "",
    };
    let expect = match m {
        _ if m.is_flag() => "holds = true",
        Measure::Transfer => "curve = [[0, 0]], tol = 1",
        Measure::RepeatTime | Measure::RepeatLevel => "curve = [[1, 0]], tol = 1",
        _ => "min = -1000",
    };
    format!("{} | {keys} | {expect}", spec::word(m))
}

#[test]
fn a_spec_is_read_strictly() {
    let head = "schema = 1\nname = \"x\"\nrate = 48000\n";
    let check = |c: &str| Plan::from_toml(&format!("{head}[[check]]\n{c}\n")).map(|_| ());
    for m in Measure::ALL {
        assert!(!m.about().is_empty());
        assert_eq!(plan(48_000, &[&any(*m)]).checks[0].measure, *m);
    }
    let thd = "measure = \"thd\"\nat_dbfs = -6\n";
    for (c, says) in [
        ("measure = \"thq\"\nexpect = { max = 0 }".into(), "thq"),
        ("measure = \"thd\"\nexpect = { max = 0 }".into(), "check 1 at line 4: thd needs at_dbfs"),
        (format!("{thd}expect = {{ mux = 0 }}"), "mux"),
        (format!("{thd}expect = {{ max = 0, range = [0, 1] }}"), "one of"),
        (format!("{thd}expect = {{ value = 0 }}"), "tol"),
        (format!("{thd}expect = {{ max = 0, tol = 1 }}"), "goes with a value"),
        (format!("{thd}expect = {{ max = nan }}"), "finite"),
        (format!("{thd}expect = {{ range = [1, 0] }}"), "nothing is over"),
        (format!("{thd}expect = {{ holds = true }}"), "a number, in dB"),
        (format!("{thd}expect = {{ curve = [[-6, 0]], tol = 1 }}"), "leave out at_dbfs"),
        (format!("{thd}weighting = \"a\"\nexpect = {{ max = 0 }}"), "no use for weighting"),
        (format!("{thd}probe = \"silence\"\nexpect = {{ max = 0 }}"), "but on tones or level-steps"),
        (format!("{thd}at_hz = 30000\nexpect = {{ max = 0 }}"), "30000 Hz"),
        ("measure = \"thd\"\nat_dbfs = -0.5\nexpect = { max = 0 }".into(), "the ceiling, -1"),
        ("measure = \"static_curve\"\nat_dbfs = -6.5\nexpect = { max = 0 }".into(), "whole dB"),
        ("measure = \"linear\"\nexpect = { max = 0 }".into(), "holds = true"),
        ("measure = \"latency\"\nexpect = { curve = [[0, 0]], tol = 0 }".into(), "one number"),
        ("measure = \"transfer\"\nexpect = { curve = [[2, 0]], tol = 0 }".into(), "inside the probe's"),
    ] {
        let e = check(&c).unwrap_err();
        assert!(e.contains(says), "{c}\ngave: {e}");
    }
    // serde's own refusal has the line.
    assert!(check(&format!("{thd}expect = {{ mux = 0 }}")).unwrap_err().contains("line 7"));
    let says = |text: &str| Plan::from_toml(text).unwrap_err();
    assert!(says(&head.replace("1", "2")).contains("schema 2"));
    assert!(says(head).contains("it has no checks"));
    assert!(says(&format!("schema = 2\n{}check = []", &head[11..])).contains("schema 2"));
    assert!(says(&format!("{head}check = []")).contains("no checks"));
}

#[test]
fn the_report_is_json_with_these_fields_and_the_same_each_time() {
    let text = r#"
        schema = 1
        name = "a gain"
        rate = 48000
        [[check]]
        measure = "gain"
        at_dbfs = -6
        expect = { db = -6.0206, tol = 0.01 }
        [[check]]
        measure = "response"
        expect = { curve = [[100, -6.02], [1000, 0.0, 0.5]], tol = 0.01 }
        why = "wrong on purpose"
    "#;
    let p = Plan::from_toml(text).unwrap();
    let half = || each(|x, _| 0.5 * x);
    let mut r = run(&p, half);
    r.rig("held key gain", Err("a step".into()));
    let json: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    let keys = |v: &serde_json::Value| v.as_object().unwrap().keys().cloned().collect::<Vec<_>>().join(" ");
    assert_eq!(keys(&json), "schema engine name rate process checks summary");
    assert_eq!(keys(&json["process"]), "way latency_samples gates gates_said");
    assert_eq!(
        keys(&json["process"]["gates"]),
        "finite latency linear time_invariant deterministic probe_under_ceiling"
    );
    assert_eq!(keys(&json["checks"][0]), "n measure at_dbfs value unit method floor valid expect verdict");
    assert_eq!(
        keys(&json["checks"][1]),
        "n measure value at unit method floor valid points expect why verdict"
    );
    assert_eq!(keys(&json["checks"][2]), "n rig reason verdict");
    // The point that's furthest out is the one shown.
    assert_eq!((&json["checks"][1]["at"], &json["checks"][1]["verdict"]), (&1000.0.into(), &"fail".into()));
    assert_eq!(json["summary"], serde_json::json!({ "pass": 1, "fail": 2, "invalid": 0 }));
    let mut again = run(&p, half);
    again.rig("held key gain", Err("a step".into()));
    assert_eq!(again.to_json(), r.to_json());

    let d = core_scratch::Scratch::new("analyze-probe-report");
    let (one, two) = (r.write(&d, "gain").unwrap(), r.write(&d, "gain").unwrap());
    assert!(one.ends_with("gain-001.json") && two.ends_with("gain-002.json"));
    assert_eq!(std::fs::read_to_string(one).unwrap(), r.to_json());
}
