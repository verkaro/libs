use analyze_testkit::rigs::{Broken, Fault, Unit};

use super::*;
use crate::self_test::each;
use crate::{Plan, Verdict, run};

fn spec(pack: &str, rest: &str) -> String {
    format!("schema = 1\nname = \"a unit\"\nrate = 48000\npack = \"{pack}\"\n{rest}")
}

/// Something to state for each pack that needs it.
const STATED: [(&str, &str); 13] = [
    ("eq", "[stated]\ncurve = [[100, 0], [1000, 0], [10000, 0]]\n"),
    ("compressor", "[stated]\nquiet_dbfs = -60\ncurve = [[-60, -60], [-10, -10]]\n"),
    ("deesser", "[stated]\ness_hz = 6000\ncuts = [[-20, -6]]\nset_ms = 3\nlet_go_ms = 200\n"),
    ("limiter", "[stated]\nceiling_dbtp = -1\nlatency_samples = 0\n"),
    ("expander", "[stated]\nopen_dbfs = -10\nthreshold_dbfs = -40\ncurve = [[-60, -80], [-10, -10]]\n"),
    ("distortion", ""),
    ("crush", ""),
    ("echo", "[stated]\ntimes = [[1, 4800]]\nlevels = [[1, -6]]\nends_secs = 1\n"),
    ("modulation", ""),
    ("wear", ""),
    ("pitch", "[stated]\nshift = [[55, 700], [440, 700]]\n"),
    ("width", ""),
    ("synth", ""),
];

#[test]
fn every_pack_is_read_with_what_it_needs_and_not_without() {
    // The prints' has its own test, in `print`.
    let all: Vec<Pack> = Pack::all().into_iter().filter(|p| !p.for_prints).collect();
    let aliasing = ("aliasing", "at_dbfs = \"$loud_dbfs\", below_hz = \"$heard_to_hz\"", "{ max = -90 }");
    let checks = Pack::named("distortion").unwrap().checks();
    assert!(checks.iter().any(|(m, at, e)| (m.as_str(), at.as_str(), e.as_str()) == aliasing), "{checks:?}");
    assert_eq!(all.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), STATED.map(|s| s.0));
    for (p, (name, stated)) in all.iter().zip(STATED) {
        assert_eq!(p.schema, 1);
        let plan = Plan::from_toml(&spec(name, stated)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let packed = plan.pack.as_ref().unwrap();
        assert!(plan.checks.iter().all(|c| c.from_pack));
        assert_eq!(plan.checks.len() + packed.left_out.len(), p.checks().len(), "{name}");
        // Everything there is to state, stated: every check is one the engine can make, and every name in
        // the pack is one it says it takes.
        let numbers = |s: &State| match s.name.as_str() {
            "curve" if name == "compressor" => "[[-60, -60], [-10, -20]]".to_string(),
            "times" | "levels" => "[[1, 10], [2, 20]]".into(),
            "cuts" => "[[-50, -6], [-10, -6]]".into(),
            "curve" if name == "expander" => "[[-60, -80], [-10, -10]]".into(),
            "curve" | "phase" | "images" | "darkening" | "products" | "hiss_bands" | "shift" => {
                "[[100, 0], [1000, 0]]".into()
            }
            n if n.ends_with("_dbfs") => "-20".into(),
            n if n.ends_with("hz") => "440".into(),
            _ => "1".into(),
        };
        let every: String = p.states().iter().map(|s| format!("{} = {}\n", s.name, numbers(s))).collect();
        let plan = Plan::from_toml(&spec(name, &format!("[stated]\n{every}")));
        let plan = plan.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert!(plan.pack.unwrap().left_out.is_empty(), "{name}");
        assert!(
            p.states()
                .iter()
                .all(|s| p.check.iter().any(|c| c.to_string().contains(&format!("\"${}\"", s.name))))
        );
        if p.states().iter().any(|s| s.needed) {
            let e = Plan::from_toml(&spec(name, "")).unwrap_err();
            assert!(e.contains(&format!("{name} needs ")), "{e}");
        }
    }
}

#[test]
fn what_a_pack_cant_take_is_refused() {
    for (text, why) in [
        (spec("reverb", ""), "there's no such pack. There's eq, compressor"),
        (
            spec("print", ""),
            "pack = \"print\" is for a finished sound, a spec with [print]. For a process there's eq, ",
        ),
        (spec("distortion", "[stated]\nthreshhold = 3\n"), "distortion has no use for threshhold. It takes "),
        (spec("distortion", "[stated]\nquiet_db = \"loud\"\n"), "[stated], for distortion's gain"),
        (spec("distortion", "[stated]\nquiet_dbfs = 3\n"), "3 dBFS isn't between"),
        ("schema = 1\nname = \"x\"\nrate = 48000\n[stated]\na = 1\n".into(), "[stated] is for a pack"),
        (
            spec("distortion", "[[check]]\nmeasure = \"gain\"\nexpect = { value = 0, tol = 1 }\n"),
            "check 1 at line 5",
        ),
    ] {
        let e = Plan::from_toml(&text).unwrap_err();
        assert!(e.contains(why), "{e}");
    }
}

#[test]
fn a_specs_own_check_stands_for_the_packs_and_says_why_if_its_looser() {
    let own = |keys: &str| {
        spec("distortion", &format!("[[check]]\nmeasure = \"aliasing\"\nat_dbfs = -6\n{keys}\n"))
    };
    let aliasing = |p: &Plan| -> Vec<Check> {
        p.checks.iter().filter(|c| c.measure == Measure::Aliasing).cloned().collect()
    };
    // Tighter: there's one, and it's the spec's. The probe named or not, it's the same check.
    for keys in [
        "below_hz = 20000\nexpect = { max = -100 }",
        "below_hz = 20000\nprobe = \"high-sines\"\nexpect = { max = -90 }",
    ] {
        let of = aliasing(&Plan::from_toml(&own(keys)).unwrap());
        assert_eq!((of.len(), of[0].from_pack), (1, false), "{keys}");
    }
    let e = Plan::from_toml(&own("below_hz = 20000\nexpect = { max = -80 }")).unwrap_err();
    assert!(e.contains("it's looser than distortion's, {\"max\":-90.0}: say why"), "{e}");
    let p = Plan::from_toml(&own(
        "below_hz = 20000\nexpect = { max = -80 }\nwhy = \"twice the rate, 2026-12-23\"",
    ))
    .unwrap();
    assert_eq!(aliasing(&p).len(), 1);
    // Somewhere else, it's another check, and the pack's is still made.
    let of = aliasing(&Plan::from_toml(&own("at_hz = 5000\nexpect = { max = -80 }")).unwrap());
    assert_eq!(of.iter().map(|c| c.from_pack).collect::<Vec<_>>(), [true, false]);
    // A flag turned round is looser too, and a curve with a point fewer.
    let flag = "[[check]]\nmeasure = \"time_invariant\"\nexpect = { holds = false }\n";
    assert!(Plan::from_toml(&spec("distortion", flag)).unwrap_err().contains("looser"));
    let curve = |points: &str| {
        let check =
            format!("[[check]]\nmeasure = \"response\"\nexpect = {{ curve = [{points}], tol = 0.005 }}\n");
        Plan::from_toml(&spec("eq", &format!("{}{check}", STATED[0].1)))
    };
    assert!(curve("[100, 0], [1000, 0]").unwrap_err().contains("looser"));
    assert!(curve("[100, 0], [1000, 0], [10000, 0], [12000, 1]").is_ok());
}

/// Which of the checks failed.
fn failed<U: Unit>(text: &str, make: impl Fn() -> U, fault: Option<Fault>) -> Vec<String> {
    let plan = Plan::from_toml(text).unwrap();
    let r = match fault {
        Some(f) => run(&plan, || Broken::new(make(), f)),
        None => run(&plan, make),
    };
    // What isn't a number spoils other readings, and they're said to be invalid, not wrong.
    if fault != Some(Fault::Quiet) {
        let lines: Vec<String> = r.outcomes.iter().map(|o| o.line()).collect();
        assert_eq!(r.count(Verdict::Invalid), 0, "{lines:?}");
    }
    r.outcomes.iter().filter(|o| o.verdict == Verdict::Fail).map(|o| o.name.clone()).collect()
}

#[test]
fn a_wire_passes_the_eqs_and_each_fault_is_named_by_its_check() {
    let text = spec("eq", STATED[0].1);
    let wire = || each(|x: f64, _: usize| x);
    assert_eq!(failed(&text, wire, None), [""; 0]);
    let of = |f| failed(&text, wire, Some(f));
    assert!(of(Fault::Dc).contains(&"dc".to_string()));
    assert_eq!(of(Fault::Quiet), ["finite"]);
}

#[test]
fn the_report_says_what_wasnt_checked() {
    let plan = Plan::from_toml(&spec("distortion", "[stated]\nsymmetric_at_dbfs = -6\n")).unwrap();
    let r = run(&plan, || each(|x, _| x));
    let j: serde_json::Value = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(
        (&j["pack"]["name"], &j["pack"]["stated"]["symmetric_at_dbfs"]),
        (&json!("distortion"), &json!(-6))
    );
    assert_eq!(j["pack"]["left_out"][0]["measure"], "hysteresis");
    assert_eq!(j["checks"][0]["from_pack"], true);
    let lines = r.pack.unwrap().lines();
    assert!(lines[0].starts_with("left out hysteresis: memoryless_hz isn't stated"), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("not checked: ")), "{lines:?}");
    // By files, what can't be seen in one is left out as well, and never invalid.
    let by = plan.by_files();
    assert!(by.checks.iter().all(|c| c.measure != Measure::Blocks));
    assert!(by.pack.unwrap().left_out.iter().any(|l| l.0 == "blocks"));
    // The spec's own is what it asked for, and stays.
    let own = spec("distortion", "[[check]]\nmeasure = \"blocks\"\nexpect = { holds = true }\n");
    assert!(Plan::from_toml(&own).unwrap().by_files().checks.iter().any(|c| c.measure == Measure::Blocks));
}
