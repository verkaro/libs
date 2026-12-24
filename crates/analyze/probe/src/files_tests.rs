//! By files: the same report as in-process, what's late lined up, and what the files themselves can get
//! wrong. The program here is a function that reads a file and writes one; assay's own tests run one.

use std::cell::Cell;
use std::io;
use std::path::Path;

use analyze_testkit::rigs::Unit;
use core_scratch::Scratch;
use core_units::gain_to_db as db;
use file_wav::{Format, Reader, Writer};
use serde_json::Value;

use super::*;
use crate::self_test::{comp, delay, each, plan};

/// A program made of a unit: `out` as 64-bit float, or rounded to a format.
fn program<U: Unit>(
    make: impl Fn() -> U,
    format: Option<Format>,
) -> impl FnMut(&Path, &Path) -> io::Result<()> {
    move |from, to| {
        let mut r = Reader::open_any(from)?;
        let mut x = r.read_channels_f64()?;
        let mut u = make();
        match &mut x[..] {
            [l, r] => u.process2(l, r),
            [x] => u.process(x),
            _ => unreachable!(),
        }
        write(to, r.rate(), format, &x)
    }
}

fn write(to: &Path, rate: u32, format: Option<Format>, x: &[Vec<f64>]) -> io::Result<()> {
    let n = x.len() as u16;
    let mut w = match format {
        None => Writer::create_f64(to, rate, n)?,
        Some(f) => Writer::create_channels(to, rate, f, n)?,
    };
    let frames: Vec<f64> = (0..x[0].len()).flat_map(|k| x.iter().map(move |c| c[k])).collect();
    w.write_f64(&frames)?;
    w.sync(false)
}

/// A folder's name that no other thread's test has.
fn mine(name: &str) -> String {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    format!("{name}-{}", NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
}

fn by_command<U: Unit>(p: &Plan, make: impl Fn() -> U) -> Report {
    run_files(p, Scratch::new(mine("probe-files")), false, program(make, None)).unwrap()
}

/// `plan`, with a `[process]`.
fn told(checks: &[&str], process: &str) -> Plan {
    let p: Process = toml::from_str(process).unwrap();
    Plan { process: p, ..plan(48_000, checks) }
}

/// One of everything that can be read by files.
const ALL: &[&str] = &[
    "gain | at_dbfs = -6 | min = -1000",
    "response | | curve = [[100, 0], [1000, 0], [10000, 0]], tol = 0.1",
    "phase | at_hz = 1000 | min = -1000",
    "latency | | min = -1000",
    "thd | at_dbfs = -6 | min = -1000",
    "thd_n | at_dbfs = -6 | min = -1000",
    "harmonic | at_dbfs = -6, harmonic = 3 | min = -1000",
    "static_curve | | curve = [[-60, 0], [-20, 0], [-1, 0]], tol = 1",
    "transfer | | curve = [[-0.5, 0], [0.5, 0]], tol = 1",
    "hysteresis | | max = 1000",
    "imd | | min = -1000",
    "aliasing | at_hz = 18000 | min = -1000",
    "attack | | min = -1000",
    "tremolo_depth | secs = 2 | min = -1000",
    "peak | at_dbfs = -6 | min = -1000",
    "loudness | at_dbfs = -20 | min = -1000",
    "self_noise | | min = -1000",
    "clicks | | min = -1000",
    "crosstalk | | min = -1000",
    "balance | | min = -1000",
    "linear | | holds = true",
    "time_invariant | | holds = true",
    "deterministic | | holds = true",
    "finite | | holds = true",
];

/// The same readings within 1e-9, the same words, the same verdicts.
fn alike(a: &Report, b: &Report) {
    for (a, b) in a.outcomes.iter().zip(&b.outcomes) {
        let same = |x: Option<f64>, y: Option<f64>| match (x, y) {
            (Some(x), Some(y)) => (x - y).abs() <= 1e-9,
            (x, y) => x == y,
        };
        assert_eq!((a.verdict, &a.reason), (b.verdict, &b.reason), "{}\n{}", a.line(), b.line());
        // What's under the floor is what the arithmetic left, and needn't be the same.
        let nothing = a.floor.is_some_and(|f| a.value.is_some_and(|v| v <= f + 10.0));
        assert!(nothing || same(a.value, b.value), "{}\n{}", a.line(), b.line());
        assert!(nothing || a.points.iter().zip(&b.points).all(|(x, y)| same(x.1, y.1)), "{}", a.line());
    }
}

fn cubic() -> impl Unit {
    each(|x, _| x - x * x * x / 3.0)
}

/// A one-pole low-pass at about 1 kHz.
fn pole() -> impl Unit {
    each({
        let mut y = 0.0;
        move |x, _| {
            y += 0.12 * (x - y);
            y
        }
    })
}

#[test]
fn a_report_is_the_same_by_files() {
    let p = plan(48_000, ALL);
    fn both<U: Unit>(p: &Plan, make: impl Fn() -> U + Copy) {
        let (inside, files) = (run(p, make), by_command(p, make));
        assert_eq!((inside.ran().unwrap().way, files.ran().unwrap().way), ("in-process", "by-command"));
        alike(&inside, &files);
        assert!(
            files.ran().unwrap().gates.mark.as_ref().is_some_and(|g| g.ok),
            "{:?}",
            files.ran().unwrap().gates.mark
        );
        assert!(files.ran().unwrap().gates.length.as_ref().is_some_and(|g| g.ok));
        // And made all at once, with nothing known of the process.
        let d = Scratch::new(mine("probe-made"));
        let text = toml_of(p);
        let made = make_files(&Ask::Spec(text), d.join("probes")).unwrap();
        std::fs::create_dir(d.join("out")).unwrap();
        for f in std::fs::read_dir(d.join("probes")).unwrap().map(|f| f.unwrap().path()) {
            if f.extension().is_some_and(|e| e == "wav") {
                program(make, None)(&f, &d.join("out").join(f.file_name().unwrap())).unwrap();
            }
        }
        let by_hand = measure_files(&made, d.join("out")).unwrap();
        assert_eq!(by_hand.ran().unwrap().way, "by-files");
        alike(&inside, &by_hand);
    }
    std::thread::scope(|s| {
        s.spawn(|| both(&p, || each(|x, _| 0.5 * x)));
        s.spawn(|| both(&p, || delay(37)));
        s.spawn(|| both(&p, cubic));
        s.spawn(|| both(&p, pole));
    });
}

/// The plan's checks as a spec again.
fn toml_of(p: &Plan) -> String {
    let mut s = format!("schema = 1\nname = \"x\"\nrate = {}\nceiling_dbfs = {}\n", p.rate, p.ceiling_dbfs);
    for c in &p.checks {
        s += &format!("[[check]]\n{}\n", toml::to_string(c).unwrap().replace("[expect]", "[check.expect]"));
    }
    s
}

/// One unit and then another.
struct Late<A, B>(A, B);

impl<A: Unit, B: Unit> Unit for Late<A, B> {
    fn process(&mut self, x: &mut [f64]) {
        self.0.process(x);
        self.1.process(x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.0.process2(l, r);
        self.1.process2(l, r);
    }
    fn gr_db(&self) -> f64 {
        self.0.gr_db()
    }
}

#[test]
fn a_thousand_samples_late_is_lined_up_to_the_sample() {
    let checks = [
        "latency | | value = 1000, tol = 0",
        "hysteresis | | max = 1e-8",
        "transfer | | curve = [[-0.5, -0.458333333333], [0.9, 0.657]], tol = 1e-6",
        "group_delay | at_hz = 1000 | value = 1000, tol = 1e-6",
    ];
    let r = by_command(&plan(48_000, &[checks[0], checks[1], checks[3]]), || delay(1000));
    r.must_pass();
    assert_eq!(r.ran().unwrap().gates.mark.as_ref().unwrap().said, "1000 samples late on every probe");
    by_command(&plan(48_000, &checks[..3]), || Late(cubic(), delay(1000))).must_pass();
    // A compressor's time, a thousand late.
    let time = ["attack | probe = \"dc-step\" | value = 5, tol_pct = 1"];
    by_command(&plan(48_000, &time), || Late(comp(48_000, 0.005, 0.0), delay(1000))).must_pass();
}

#[test]
fn a_program_thats_never_as_late_twice_cant_be_timed() {
    let n = Cell::new(0);
    let r = run_files(
        &plan(
            48_000,
            &["latency | | min = 0", "attack | | min = 0", "gain | at_dbfs = -6 | value = 0, tol = 1e-9"],
        ),
        Scratch::new("probe-astray"),
        false,
        |i, o| {
            n.set(n.get() + 1);
            program(|| delay(n.get()), None)(i, o)
        },
    )
    .unwrap();
    let verdicts: Vec<_> = r.outcomes.iter().map(|o| o.verdict).collect();
    assert_eq!(verdicts, [Verdict::Invalid, Verdict::Invalid, Verdict::Pass], "{}", r.to_json());
    assert!(r.outcomes[0].reason.as_ref().unwrap().contains("it can't be timed, the sync mark was"));
    assert_eq!(r.exit_code(), 2);
}

#[test]
fn a_mark_that_rings_on_is_found_out() {
    // Three seconds to fall 60 dB, or a half back 500 ms later: the mark is under every probe.
    let ring = || {
        each({
            let (mut a, mut b) = (0.0, 0.0);
            let r = 10f64.powf(-3.0 / (3.0 * 48_000.0));
            let w = std::f64::consts::TAU * 3000.0 / 48_000.0;
            move |x, _| {
                let y = 0.01 * x + 2.0 * r * w.cos() * a - r * r * b;
                (b, a) = (a, y);
                y
            }
        })
    };
    let echo = || {
        each({
            let mut line = std::collections::VecDeque::from(vec![0.0; 24_000]);
            move |x: f64, _| {
                line.push_back(x);
                x + 0.5 * line.pop_front().unwrap()
            }
        })
    };
    let checks = ["linear | | holds = true", "latency | | value = 0, tol = 0", "finite | | holds = true"];
    let off = told(&checks, "mark = \"off\"\nlatency_samples = 0");
    let says = |r: &Report| {
        assert_eq!(r.exit_code(), 2, "{}", r.to_json());
        let why = r.outcomes[0].reason.clone().unwrap();
        assert!(why.contains("still ringing") && why.contains("mark = \"off\""), "{why}");
        assert_eq!(r.outcomes[2].verdict, Verdict::Pass);
        let mark = r.ran().unwrap().gates.mark.as_ref().unwrap();
        assert!(!mark.ok && mark.said.contains("still ringing"), "{}", mark.said);
    };
    says(&by_command(&plan(48_000, &checks), ring));
    says(&by_command(&plan(48_000, &checks), echo));
    let r = by_command(&off, echo);
    r.must_pass();
    assert!(r.ran().unwrap().gates.mark.is_none());
    let json: Value = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(json["process"]["mark"], "off");
    assert_eq!(json["process"]["latency_declared"], true);
    // Hiss that's never the same twice is always there, and isn't ringing.
    let seed = Cell::new(0);
    let hiss = || {
        seed.set(seed.get() + 1);
        crate::self_test::hiss(1e-4, seed.get())
    };
    let r = by_command(&plan(48_000, &["self_noise | | value = -76.99, tol = 0.1"]), hiss);
    r.must_pass();
}

#[test]
fn a_declared_latency_is_taken_at_its_word() {
    let p = told(
        &["transfer | | curve = [[0.5, 0.5]], tol = 1e-9", "latency | | value = 37, tol = 0"],
        "mark = \"off\"\nlatency_samples = 37",
    );
    by_command(&p, || delay(37)).must_pass();
    run(&p, || delay(37)).must_pass();
    // Declared wrong: it's lined up wrong, and what an impulse says is still what's measured.
    let p = told(
        &["hysteresis | | max = 1e-6", "latency | | value = 37, tol = 0"],
        "mark = \"off\"\nlatency_samples = 30",
    );
    let r = by_command(&p, || delay(37));
    assert_eq!((r.outcomes[0].verdict, r.outcomes[1].verdict), (Verdict::Fail, Verdict::Pass));
}

#[test]
fn a_file_cut_short_is_nothing_to_go_by() {
    let r = run_files(
        &plan(48_000, &["gain | at_dbfs = -6 | value = 0, tol = 1", "finite | | holds = true"]),
        Scratch::new("probe-short"),
        false,
        |i, o| {
            let mut x = Reader::open_any(i)?.read_channels_f64()?;
            x.iter_mut().for_each(|c| c.truncate(c.len() - 10));
            write(o, 48_000, None, &x)
        },
    )
    .unwrap();
    assert!(r.outcomes[0].reason.as_ref().unwrap().contains("cut short: 10 samples short"));
    assert_eq!((r.outcomes[1].verdict, r.exit_code()), (Verdict::Pass, 2));
    // Longer is a tail, and is as good.
    let long = |i: &Path, o: &Path| {
        let mut x = Reader::open_any(i)?.read_channels_f64()?;
        x.iter_mut().for_each(|c| c.extend([0.3; 5000]));
        write(o, 48_000, None, &x)
    };
    run_files(
        &plan(48_000, &["gain | at_dbfs = -6 | value = 0, tol = 1e-9"]),
        Scratch::new("probe-long"),
        false,
        long,
    )
    .unwrap()
    .must_pass();
}

#[test]
fn a_floor_is_what_the_files_format_can_hold() {
    let checks = ["thd | at_dbfs = -6 | max = -80", "self_noise | | max = -90", "linear | | holds = true"];
    let floor = |format: Option<Format>| {
        let d = Scratch::new(mine("probe-floor"));
        let r = run_files(&plan(48_000, &checks), &d, false, program(|| each(|x, _| x), format)).unwrap();
        (r.outcomes[0].floor.unwrap(), r.outcomes[1].floor.unwrap(), r)
    };
    let (thd, quiet, r) = floor(Some(Format::F32));
    r.must_pass();
    assert!((-151.0..-140.0).contains(&thd) && quiet == -200.0, "{thd} {quiet}");
    let (thd, quiet, r) = floor(Some(Format::S24));
    assert!((-140.0..-130.0).contains(&thd) && (quiet + 144.5).abs() < 0.1, "{thd} {quiet}");
    r.must_pass();
    let (thd, quiet, _) = floor(None);
    assert!(thd < -190.0 && quiet == -200.0, "{thd} {quiet}");
    // What a 32-bit file is rounded by isn't distortion that's been found.
    let p = plan(48_000, &["thd | at_dbfs = -6 | range = [-170, -152]"]);
    let d = Scratch::new("probe-under");
    let r = run_files(&p, &d, false, program(|| each(|x, _| x), Some(Format::F32))).unwrap();
    assert_eq!(r.outcomes[0].verdict, Verdict::Invalid, "{}", r.outcomes[0].line());
}

#[test]
fn a_program_of_one_channel_or_that_only_makes_two() {
    let mono = told(
        &[
            "gain | at_dbfs = -6 | value = 0, tol = 1e-9",
            "balance | | value = 0, tol = 1",
            "deterministic | | holds = true",
        ],
        "channels = 1",
    );
    let r = run_files(&mono, Scratch::new("probe-mono"), false, |i, o| {
        let x = Reader::open_any(i)?.read_channels_f64()?;
        assert_eq!(x.len(), 1, "played in two");
        write(o, 48_000, None, &x)
    })
    .unwrap();
    assert!(r.outcomes[1].reason.as_ref().unwrap().contains("channels = 1"));
    assert_eq!((r.outcomes[0].verdict, r.outcomes[2].verdict), (Verdict::Pass, Verdict::Pass));
    // Two alike for one is one; two that aren't has no one answer.
    let p = plan(48_000, &["gain | at_dbfs = -6 | value = 0, tol = 1e-9"]);
    let two = |right: f64| {
        move |i: &Path, o: &Path| {
            let mut x = Reader::open_any(i)?.read_channels_f64()?;
            if x.len() == 1 {
                x.push(x[0].iter().map(|v| right * v).collect());
            }
            write(o, 48_000, None, &x)
        }
    };
    run_files(&p, Scratch::new("probe-two"), false, two(1.0)).unwrap().must_pass();
    let e = run_files(&p, Scratch::new("probe-two-apart"), false, two(0.5)).unwrap_err();
    assert!(e.to_string().contains("2 came back that aren't alike"), "{e}");
}

#[test]
fn what_stops_a_run_is_an_error_and_leaves_its_file() {
    let p = plan(48_000, &["gain | at_dbfs = -6 | value = 0, tol = 1"]);
    let d = Scratch::new("probe-broken");
    let ran = Cell::new(0);
    let e = run_files(&p, &d, false, |_, _| {
        ran.set(ran.get() + 1);
        if ran.get() < 3 { Ok(()) } else { Err(io::Error::other("no such chain")) }
    });
    // It said it was well and wrote nothing.
    assert!(e.unwrap_err().to_string().contains("nothing to read of"));
    assert_eq!((ran.get(), d.join("in-001.wav").exists()), (1, true));
    let d = Scratch::new("probe-broken-2");
    let e = run_files(&p, &d, false, |_, _| Err(io::Error::other("no such chain"))).unwrap_err();
    assert_eq!(e.to_string(), "no such chain");
    let e = run_files(&p, Scratch::new("probe-rate"), false, |i, o| {
        write(o, 44_100, None, &Reader::open_any(i)?.read_channels_f64()?)
    });
    assert!(e.unwrap_err().to_string().contains("is at 44100 Hz, and was played at 48000"));
    // A file already there might be an older run's.
    let d = Scratch::new("probe-there");
    std::fs::write(d.join("out-001.wav"), "x").unwrap();
    let e = run_files(&p, &d, false, program(|| each(|x, _| x), None)).unwrap_err();
    assert!(e.to_string().contains("is there already"));
    // Kept if asked, and otherwise gone.
    let d = Scratch::new("probe-kept");
    run_files(&p, &d, true, program(|| each(|x, _| x), None)).unwrap();
    assert!(d.join("in-001.wav").exists() && d.join("out-001.wav").exists());
    let d = Scratch::new("probe-gone");
    run_files(&p, &d, false, program(|| each(|x, _| x), None)).unwrap();
    assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 0);
}

#[test]
fn a_reading_with_nothing_expected() {
    let d = Scratch::new("probe-reading");
    let what = vec![Measure::Thd, Measure::Response, Measure::Latency, Measure::Transfer, Measure::Linear];
    let ask = Ask::Read { rate: 24_000, what };
    let made = make_files(&ask, d.join("probes")).unwrap();
    // A folder that's there is somebody's.
    assert_eq!(make_files(&ask, d.join("probes")).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
    std::fs::create_dir(d.join("out")).unwrap();
    let e = measure_files(&made, d.join("out")).unwrap_err();
    assert!(e.to_string().contains("nothing to read of"), "{e}");
    let bent = || each(|x: f64, _| x + 0.1 * x * x);
    let json: Value = serde_json::from_str(&std::fs::read_to_string(&made).unwrap()).unwrap();
    for p in json["probes"].as_array().unwrap() {
        let f = p["file"].as_str().unwrap();
        program(bent, None)(&d.join("probes").join(f), &d.join("out").join(f)).unwrap();
    }
    let r = measure_files(&made, d.join("out")).unwrap();
    assert_eq!((r.exit_code(), r.count(Verdict::Read)), (0, 5), "{}", r.to_json());
    // H2 of x + a·x² is a·A/2 of the fundamental, at every level.
    let points = &r.outcomes[0].points;
    assert_eq!((points.len(), points[79].0, points[79].2), (80, -1.0, Verdict::Read));
    assert!((points[79].1.unwrap() - (db(0.05) - 1.0)).abs() < 1e-6, "{:?}", points[79]);
    let json: Value = serde_json::from_str(&r.to_json()).unwrap();
    assert_eq!(json["summary"]["read"], 5);
    assert!(json["checks"][0].get("expect").is_none() && json["checks"][0].get("value").is_none());
    assert_eq!(json["checks"][4]["value"], false);

    // A probe that's been changed isn't one that can be judged by.
    let f = json_file(&made);
    let x = Reader::open_any(&f).unwrap().read_channels_f64().unwrap();
    std::fs::remove_file(&f).unwrap();
    write(&f, 24_000, Some(Format::F32), &x).unwrap();
    let e = measure_files(&made, d.join("out")).unwrap_err();
    assert!(e.to_string().contains("isn't the probe this engine makes"), "{e}");
    // Every measure can be asked for with nothing said of it.
    for rate in SELF_TEST_RATES {
        Plan::reading(rate, Measure::ALL).unwrap();
    }
}

/// The manifest's second probe: the first is plain noise a 32-bit float can hold.
fn json_file(manifest: &Path) -> std::path::PathBuf {
    let json: Value = serde_json::from_str(&std::fs::read_to_string(manifest).unwrap()).unwrap();
    manifest.with_file_name(json["probes"][1]["file"].as_str().unwrap())
}

#[test]
fn a_process_is_read_strictly() {
    let check = "[[check]]\nmeasure = \"latency\"\nexpect = { max = 0 }\n";
    let read = |p: &str| {
        Plan::from_toml(&format!("schema = 1\nname = \"x\"\nrate = 48000\n[process]\n{p}\n{check}"))
    };
    let p = read("command = [\"futz\", \"print\", \"{in}\", \"--to={out}\"]").unwrap().process;
    assert_eq!((p.mark, p.channels, p.command.len()), (Mark::On, 2, 4));
    for (p, says) in [
        ("comand = []", "comand"),
        ("command = [\"futz\", \"{in}\"]", "need {out}"),
        ("command = [\"{in}\", \"{out}\"]", "need {in}"),
        ("mark = \"off\"", "needs latency_samples"),
        ("latency_samples = 3", "goes with mark = \"off\""),
        ("mark = \"off\"\nlatency_samples = 1.5", "1.5"),
        ("mark = \"off\"\nlatency_samples = -1", "-1"),
        ("channels = 3", "isn't 1 or 2"),
    ] {
        let e = read(p).unwrap_err();
        assert!(e.contains(says), "{p}\ngave: {e}");
    }
}

/// A sound cut to three quarters, or gone on with to one and a half: its pitch is as it was. It passes if
/// it's said to be that long, and if it isn't, its length fails and nothing else is believed.
#[test]
fn a_stretch_is_as_long_as_it_says() {
    let stretch = |by: f64| {
        move |from: &Path, to: &Path| {
            let mut r = Reader::open_any(from)?;
            let mut x = r.read_channels_f64()?;
            let n = (by * x[0].len() as f64).round() as usize;
            x.iter_mut().for_each(|c| c.resize(n, 0.0));
            write(to, r.rate(), None, &x)
        }
    };
    let spec = |length: f64, mark: &str| {
        Plan::from_toml(&format!(
            "schema = 1\nname = \"a stretch\"\nrate = 48000\npack = \"pitch\"\n[stated]\n\
             shift = [[110, 0], [880, 0]]\nformant_cents = 0\nlength = {length}\n\
             [process]\nlength = {length}\nmark = \"{mark}\"\nlatency_samples = 0\n"
        ))
    };
    let run = |says: f64, by: f64| {
        run_files(&spec(says, "off").unwrap(), Scratch::new(mine("probe-files")), false, stretch(by)).unwrap()
    };
    run(0.75, 0.75).must_pass();
    run(1.5, 1.5).must_pass();
    let short = run(0.75, 0.7);
    let length = short.outcomes.iter().find(|o| o.name == "length").unwrap();
    assert_eq!((length.verdict, length.value), (Verdict::Fail, Some(0.7)));
    let shift = short.outcomes.iter().find(|o| o.name == "shift").unwrap();
    assert!(shift.reason.as_ref().unwrap().contains("cut short"), "{}", shift.line());
    assert_eq!(run(1.5, 1.6).not_passed(), ["length"]);
    assert!(spec(1.5, "on").unwrap_err().contains("mark = \"off\""));
    assert!(spec(20.0, "off").unwrap_err().contains("0.1 and 10"));
}
