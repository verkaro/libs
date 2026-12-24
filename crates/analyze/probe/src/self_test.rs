//! The self-test: the engine on processes whose answers are known (assay's brief, section 9; its
//! milestone 1, session C, 2026-12-22). Each process here is a few lines of plain arithmetic, never
//! taken from a `dsp` crate, so a mistake in a unit can't hide a mistake in the measuring; and each
//! answer comes from the arithmetic, not from what the engine once read.

use std::f64::consts::{PI, TAU};

use analyze_testkit::measure::{self, Gap};
use analyze_testkit::rigs::{self, Unit, same};
use analyze_testkit::signal::{Rng, faded, sine};
use core_units::{db_to_gain as level, gain_to_db as db};
use libm::{cos, exp, log2, sin};

use crate::print::{PrintPlan, judge, judge_against};
use crate::report::{Asked, Outcome, Report, Verdict};
use crate::spec::{Axis, Expect, Plan};

/// The rates it's run at.
pub const SELF_TEST_RATES: [u32; 3] = [44_100, 48_000, 96_000];

/// One known answer: what it is, what was read, and how far off that was.
#[derive(Clone, Debug, PartialEq)]
pub struct Known {
    /// The process, in words.
    pub of: &'static str,
    pub rate: u32,
    /// What was read of it, and where; of a curve, at the point furthest off.
    pub what: String,
    pub want: String,
    pub got: String,
    /// How far off, and the most allowed, in the measure's unit: for an answer that's a number, not a
    /// ceiling or a yes or no.
    pub off: Option<(f64, f64)>,
    pub ok: bool,
}

impl Known {
    /// One line, for a command to print.
    pub fn line(&self) -> String {
        let Known { of, rate, what, want, got, off, ok } = self;
        let ok = if *ok { "ok  " } else { "FAIL" };
        let off = off.map(|(o, most)| format!("; off by {o:.1e} of {most:.1e}")).unwrap_or_default();
        format!("{ok} {rate} {of}: {what}: {got}, wanted {want}{off}")
    }

    /// A check's row. `keys` is what the check was told besides its measure.
    fn read(of: &'static str, rate: u32, keys: &str, o: &Outcome) -> Known {
        let c = o.check.as_ref().expect("a check's outcome");
        let unit = c.unit();
        let axis = match c {
            Asked::Process(c) => c.measure.info().axis,
            Asked::Print(_) => None,
        };
        let number = |v: f64| format!("{v:.6} {unit}");
        let mut what = o.name.clone();
        if !keys.is_empty() {
            what += &format!(" ({keys})");
        }
        let near = match c.expect() {
            Expect::Near { value, tol } => Some((*value, *tol)),
            Expect::Curve(points) => {
                let at = o.note("at");
                let p = points.iter().find(|p| Some(p.at) == at).expect("the point that's shown");
                let axis = match axis {
                    Some(Axis::Hz) => " Hz",
                    Some(Axis::Dbfs) => " dBFS",
                    Some(Axis::Repeat) => ", counted from one",
                    _ => "",
                };
                what += &format!(" at {}{axis}", p.at);
                Some((p.value, p.tol))
            }
            _ => None,
        };
        let want = match (c.expect(), near) {
            (_, Some((value, _))) => number(value),
            (Expect::Holds(is), _) => is.to_string(),
            (Expect::Range { max, .. }, _) => format!("no more than {max} {unit}"),
            _ => unreachable!("a curve has a point"),
        };
        let got = match (o.value, o.holds(), &o.reason) {
            (_, _, Some(why)) => why.clone(),
            (Some(v), ..) => number(v),
            (_, Some(is), _) => is.to_string(),
            _ => "nothing".into(),
        };
        let off = near.zip(o.value).map(|((value, tol), v)| ((v - value).abs(), tol));
        Known { of, rate, what, want, got, off, ok: o.verdict == Verdict::Pass }
    }
}

/// The rows so far.
pub(crate) struct Table {
    pub rate: u32,
    pub rows: Vec<Known>,
}

impl Table {
    /// Each check on a process, a row each: `measure | keys | expect`.
    pub fn read<U: Unit>(&mut self, of: &'static str, make: impl Fn() -> U, checks: &[&str]) -> Report {
        let report = crate::run(&plan(self.rate, checks), make);
        self.rows_of(of, checks, report)
    }

    /// The same of a finished sound, with what its `[print]` says.
    fn judged(&mut self, of: &'static str, sound: &[&[f64]], print: &str, checks: &[&str]) -> Report {
        let report = judge(&print_plan(print, checks), sound, self.rate).expect("a sound, and no files");
        self.rows_of(of, checks, report)
    }

    /// The same, with the sound that went in.
    fn against(&mut self, of: &'static str, sound: &[f64], went_in: &[f64], checks: &[&str]) -> Report {
        let plan = print_plan("", checks);
        let report = judge_against(&plan, &[sound], &[went_in], self.rate).expect("two sounds");
        self.rows_of(of, checks, report)
    }

    fn rows_of(&mut self, of: &'static str, checks: &[&str], report: Report) -> Report {
        for (line, o) in checks.iter().zip(&report.outcomes) {
            let keys = line.split('|').nth(1).unwrap_or_default().trim();
            self.rows.push(Known::read(of, self.rate, keys, o));
        }
        report
    }

    /// A row that isn't one measure's.
    fn also(&mut self, of: &'static str, what: &str, want: &str, got: String, ok: bool) {
        let (what, want) = (what.to_string(), want.to_string());
        self.rows.push(Known { of, rate: self.rate, what, want, got, off: None, ok });
    }

    /// A number read off a finished sound, and what it should be, `tol` either way.
    fn near(&mut self, of: &'static str, what: &str, unit: &str, got: f64, want: f64, tol: f64) {
        let number = |v: f64| format!("{v:.6} {unit}");
        let off = (got - want).abs();
        self.rows.push(Known {
            of,
            rate: self.rate,
            what: what.to_string(),
            want: number(want),
            got: number(got),
            off: Some((off, tol)),
            ok: off <= tol,
        });
    }
}

/// Checks a line each, `measure | keys | expect`, as a plan. Panics on one that's refused: they're
/// written here, not by a person.
pub(crate) fn plan(rate: u32, checks: &[&str]) -> Plan {
    let head = format!("schema = 1\nname = \"a test\"\nrate = {rate}\nceiling_dbfs = 0\n");
    Plan::from_toml(&(head + &written(checks))).unwrap_or_else(|e| panic!("{e}"))
}

/// The same checks as TOML.
fn written(checks: &[&str]) -> String {
    let mut text = String::new();
    for c in checks {
        let [measure, keys, expect] = c.split('|').map(str::trim).collect::<Vec<_>>()[..] else {
            panic!("{c}")
        };
        let keys = keys.replace(", ", "\n");
        text += &format!("[[check]]\nmeasure = \"{measure}\"\n{keys}\nexpect = {{ {expect} }}\n");
    }
    text
}

/// A process made of what it does to a sample, given that sample's number; the right channel has a
/// copy of its own.
pub(crate) struct Each<F>(F, F, usize);

impl<F: FnMut(f64, usize) -> f64> Unit for Each<F> {
    fn process(&mut self, x: &mut [f64]) {
        for v in x {
            *v = self.0(*v, self.2);
            self.2 += 1;
        }
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (a, b) in l.iter_mut().zip(r) {
            (*a, *b) = (self.0(*a, self.2), self.1(*b, self.2));
            self.2 += 1;
        }
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

pub(crate) fn each<F: FnMut(f64, usize) -> f64 + Clone>(f: F) -> Each<F> {
    Each(f.clone(), f, 0)
}

/// `n` samples late.
pub(crate) fn delay(n: usize) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let mut line = vec![0.0; n];
    each(move |x, k| std::mem::replace(&mut line[k % n], x))
}

/// A filter as it's written: `Σ b·x − Σ a·y`, `a[0]` being 1.
fn filter(b: &[f64], a: &[f64]) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let (b, a) = (b.to_vec(), a.to_vec());
    let (mut xs, mut ys) = (vec![0.0; b.len()], vec![0.0; a.len()]);
    each(move |x, _| {
        xs.rotate_right(1);
        xs[0] = x;
        let ahead: f64 = b.iter().zip(&xs).map(|(b, x)| b * x).sum();
        let back: f64 = a[1..].iter().zip(&ys).map(|(a, y)| a * y).sum();
        ys.rotate_right(1);
        ys[0] = ahead - back;
        ys[0]
    })
}

/// A filter's gain in dB, its phase in degrees and its group delay in samples at `hz`, straight from
/// its coefficients: `H = B/A` at `e^jω`, and the delay `Re(B'/B) − Re(A'/A)`, `B'` being `Σ n·b·e^−jωn`.
fn answer(b: &[f64], a: &[f64], hz: f64, rate: u32) -> [f64; 3] {
    let w = TAU * hz / rate as f64;
    let side = |c: &[f64]| {
        let at = |weigh: fn(f64) -> f64| {
            c.iter().enumerate().fold((0.0, 0.0), |(re, im), (n, c)| {
                let (n, c) = (n as f64, c * weigh(n as f64));
                (re + c * cos(w * n), im - c * sin(w * n))
            })
        };
        let ((re, im), (dr, di)) = (at(|_| 1.0), at(|n| n));
        let size = re * re + im * im;
        (0.5 * db(size), libm::atan2(im, re), (dr * re + di * im) / size)
    };
    let (b, a) = (side(b), side(a));
    let turns = (b.1 - a.1) / TAU;
    [b.0 - a.0, 360.0 * (turns - turns.round()), b.2 - a.2]
}

/// A curve's points as a check writes them, from a filter's answers: 0 the gain, 1 the phase, 2 the
/// delay.
fn points(which: usize, b: &[f64], a: &[f64], hz: &[f64], rate: u32) -> String {
    hz.iter().map(|f| format!("[{f}, {}],", answer(b, a, *f, rate)[which])).collect()
}

/// A half-sample more than ten late: 22 taps of a sinc under a Blackman window, even about 10.5.
fn between() -> Vec<f64> {
    let taps: Vec<f64> = (0..22)
        .map(|n| {
            let (t, u) = (PI * (n as f64 - 10.5), TAU * (n as f64 + 0.5) / 22.0);
            sin(t) / t * (0.42 - 0.5 * cos(u) + 0.08 * cos(2.0 * u))
        })
        .collect();
    let sum: f64 = taps.iter().sum();
    taps.iter().map(|t| t / sum).collect()
}

/// The cookbook's peaking bell (Bristow-Johnson's), its `a[0]` 1.
fn bell(hz: f64, q: f64, gain_db: f64, rate: u32) -> [[f64; 3]; 2] {
    let (g, w) = (level(gain_db / 2.0), TAU * hz / rate as f64);
    let (wide, turn) = (sin(w) / (2.0 * q), -2.0 * cos(w));
    let a0 = 1.0 + wide / g;
    [[1.0 + wide * g, turn, 1.0 - wide * g], [a0, turn, 1.0 - wide / g]].map(|c| c.map(|v| v / a0))
}

/// A compressor of plain arithmetic: 4:1 over −20 dBFS, hard, its gain in dB led by a one-pole of
/// `tau` seconds (at once, for 0). It knows the tone it hears, `hz` or none, so its detector reads the
/// tone's level at once, from two samples a quarter cycle apart, and never ripples.
pub(crate) fn comp(rate: u32, tau: f64, hz: f64) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let d = if hz > 0.0 { (rate as f64 / hz / 4.0).round() as usize } else { 0 };
    let w = TAU * hz * d as f64 / rate as f64;
    let (turn, across) = (cos(w), sin(w));
    let p = if tau > 0.0 { exp(-1.0 / (tau * rate as f64)) } else { 0.0 };
    let mut past = vec![0.0; d + 1];
    let mut gr = 0.0;
    each(move |x: f64, k| {
        past[k % (d + 1)] = x;
        let b = past[(k + 1) % (d + 1)];
        let a = if d == 0 { x.abs() } else { (x * x + b * b - 2.0 * x * b * turn).max(0.0).sqrt() / across };
        let want = 0.75 * (db(a.max(1e-15)) + 20.0).max(0.0);
        gr = want + p * (gr - want);
        x * level(-gr)
    })
}

/// `x` and a hiss of `rms`, each sample's from its number and the seed.
pub(crate) fn hiss(rms: f64, seed: u64) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    each(move |x, k| x + rms * 3f64.sqrt() * Rng::new((seed << 32) + k as u64).uniform())
}

/// A line read 5 ms back, moved 1 ms each way every two seconds.
pub(crate) fn vibrato(rate: u32) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    wobble(rate, 0.001, 0.5)
}

/// A line read 5 ms back, moved `by` seconds each way `hz` times a second: between its samples, by a cubic.
pub(crate) fn wobble(rate: u32, by: f64, hz: f64) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let r = rate as f64;
    let mut line = vec![0.0; 2048];
    each(move |x, k| {
        line[k % 2048] = x;
        let back = r * (0.005 + by * sin(TAU * hz * k as f64 / r));
        let (whole, t) = (back.floor() as usize, back.fract());
        let at = |d: usize| line[(k + 2048 - d) % 2048];
        let [a, b, c, d] = [at(whole - 1), at(whole), at(whole + 1), at(whole + 2)];
        let (c1, c2) = (0.5 * (c - a), a - 2.5 * b + 2.0 * c - 0.5 * d);
        b + t * (c1 + t * (c2 + t * (0.5 * (d - a) + 1.5 * (b - c))))
    })
}

/// A tape at `speed`, under 1: all it's heard, read back that much slower, between its samples by a cubic.
pub(crate) fn slowed(speed: f64) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let mut heard = vec![];
    each(move |x, k| {
        heard.push(x);
        let at = (k as f64 * speed - 2.0).max(0.0);
        let (n, t) = (at.floor() as usize, at.fract());
        let [a, b, c, d] =
            [n.saturating_sub(1), n, n + 1, n + 2].map(|n| heard.get(n).copied().unwrap_or(0.0));
        let (c1, c2) = (0.5 * (c - a), a - 2.5 * b + 2.0 * c - 0.5 * d);
        b + t * (c1 + t * (c2 + t * (0.5 * (d - a) + 1.5 * (b - c))))
    })
}

/// Not a number, once it has heard a hundred quiet samples that aren't silence.
pub(crate) fn nan_when_quiet() -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let mut quiet = 0;
    each(move |x: f64, _| {
        quiet = if x != 0.0 && x.abs() < 1e-14 { quiet + 1 } else { 0 };
        if quiet > 100 { f64::NAN } else { x }
    })
}

/// A hundredth of the left in the right.
struct Leak;

impl Unit for Leak {
    fn process(&mut self, _: &mut [f64]) {}
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        r.iter_mut().zip(l).for_each(|(r, l)| *r += 0.01 * *l);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// Clicks on the first sample after it's set for the hundredth time, and at no other.
struct ClicksWhenSet(usize);

impl Unit for ClicksWhenSet {
    fn process(&mut self, x: &mut [f64]) {
        if self.0 == 100 {
            x[0] += 0.5;
        }
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        self.process(r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// Every known answer at `rate`, one of [`SELF_TEST_RATES`]: the engine is to be trusted there if
/// every row is `ok`. The most a row may be off is the target of assay's brief, section 7, or closer.
/// A few seconds' work, on a thread for each part.
pub fn self_test(rate: u32) -> Vec<Known> {
    assert!(SELF_TEST_RATES.contains(&rate), "the self-test isn't written for a rate of {rate}");
    let parts: [fn(&mut Table); 13] = [
        levels, filters, curves, folded, dynamics, movement, kinds, moved, faults, prints, notes, went_in,
        stands_out,
    ];
    std::thread::scope(|s| {
        let running = parts.map(|part| {
            s.spawn(move || {
                let mut t = Table { rate, rows: vec![] };
                part(&mut t);
                t.rows
            })
        });
        let rows = running.map(|r| r.join().unwrap_or_else(|fault| std::panic::resume_unwind(fault)));
        rows.into_iter().flatten().collect()
    })
}

/// What doesn't change a sound but in level, or in time.
fn levels(t: &mut Table) {
    for (of, by) in [("nothing done", 1.0), ("a gain of a half", 0.5)] {
        let make = || each(move |x, _| by * x);
        let g = db(by);
        let flat = |at: &[f64], tol: f64| {
            let at: String = at.iter().map(|at| format!("[{at}, {g}],")).collect();
            format!("curve = [{at}], tol = {tol}")
        };
        let hz = [20.0, 1000.0, 20_000.0];
        t.read(
            of,
            make,
            &[
                &format!("response | | {}", flat(&hz, 0.0001)),
                &format!("response | method = \"stepped\" | {}", flat(&hz, 0.0001)),
                &format!("response | method = \"sweep\" | {}", flat(&[40.0, 1000.0, 16_000.0], 0.1)),
                "phase | | curve = [[20, 0], [1000, 0], [20000, 0]], tol = 0.01",
                "group_delay | | curve = [[20, 0], [1000, 0], [20000, 0]], tol = 0.001",
                "latency | | value = 0, tol = 0",
                &format!("gain | | {}", flat(&[-120.0, -60.0, 0.0], 0.001)),
                &format!("gain | probe = \"level-steps\" | {}", flat(&[-80.0, 0.0], 0.001)),
                &format!("transfer | | curve = [[-0.9, {}], [0.5, {}]], tol = 1e-9", -0.9 * by, 0.5 * by),
                &format!("peak | at_dbfs = -6 | value = {}, tol = 0.001", g - 6.0),
                &format!("true_peak | at_dbfs = -6 | value = {}, tol = 0.05", g - 6.0),
                &format!("crest | at_dbfs = -6 | value = {}, tol = 0.001", db(2f64.sqrt())),
                // BS.1770-4: a full-scale 997 Hz sine in one channel is −3.01 LUFS.
                &format!(
                    "loudness | probe = \"tones\", at_hz = 997, at_dbfs = 0 | value = {}, tol = 0.005",
                    g - 3.01
                ),
                "thd | at_dbfs = 0 | max = -190",
                "thd_n | at_dbfs = 0 | max = -190",
                "aliasing | | max = -190",
                "imd | | max = -190",
                "imd | probe = \"twin-smpte\" | max = -190",
                "dc | at_dbfs = 0 | value = 0, tol = 1e-10",
                "hysteresis | | max = 1e-9",
                "self_noise | | max = -190",
                "clicks | | max = 0",
                "crosstalk | | max = -150",
                "balance | | value = 0, tol = 1e-9",
                "side | | max = -160",
                &format!("fold_down | | value = {g}, tol = 0.01"),
                &format!("product | at_hz = 1000 | value = {g}, tol = 0.001"),
                "product | at_hz = 7000 | max = -170",
                "chatter | | max = 0",
                "tremolo_depth | | max = 0.001",
                "vibrato_depth | | max = 0.001",
                "finite | | holds = true",
                "linear | | holds = true",
                "time_invariant | | holds = true",
                "deterministic | | holds = true",
                "blocks | | holds = true",
                "linked | | holds = false",
            ],
        );
        let nulls = rigs::trials(t.rate).into_iter().all(|(_, x)| {
            let mut y = x.clone();
            make().process(&mut y);
            y.iter_mut().for_each(|v| *v /= by);
            same(&x, &y)
        });
        let got = if nulls { "nothing left" } else { "something left" };
        t.also(of, "the trials, against what went in", "nothing left", got.into(), nulls);
    }
    let leaked = db(1.0 / 1.01);
    t.read(
        "a hundredth of the left in the right",
        || Leak,
        &["crosstalk | | value = -40, tol = 0.01", &format!("balance | | value = {leaked}, tol = 0.01")],
    );
}

fn filters(t: &mut Table) {
    let rate = t.rate;
    let turned = |hz: f64| points(1, &[&[0.0; 37][..], &[1.0]].concat(), &[1.0], &[hz], rate);
    t.read(
        "37 samples late",
        || delay(37),
        &[
            "latency | | value = 37, tol = 0",
            "group_delay | | curve = [[100, 37], [5000, 37], [20000, 37]], tol = 1e-6",
            &format!("phase | | curve = [{}{}], tol = 1e-6", turned(1000.0), turned(5000.0)),
            &format!("phase | method = \"stepped\" | curve = [{}], tol = 1e-6", turned(1000.0)),
            "response | | curve = [[100, 0], [20000, 0]], tol = 0.001",
            // What's drawn or timed is lined up by it.
            "hysteresis | | max = 1e-9",
            "transfer | | curve = [[-0.9, -0.9], [0.5, 0.5]], tol = 1e-9",
        ],
    );

    let taps = between();
    let pass = [100.0, 1000.0, 5000.0, 10_000.0];
    t.read(
        "10.5 samples late, by 22 taps",
        || filter(&taps, &[1.0]),
        &[
            "latency | | value = 10.5, tol = 0.01",
            &format!(
                "group_delay | | curve = [{}], tol = 0.1",
                pass.map(|f| format!("[{f}, 10.5]")).join(",")
            ),
            &format!("response | | curve = [{}], tol = 0.001", points(0, &taps, &[1.0], &pass, rate)),
            &format!("phase | | curve = [{}], tol = 0.01", points(1, &taps, &[1.0], &pass, rate)),
        ],
    );

    let low = ([0.2, 0.0, 0.0], [1.0, -0.8, 0.0]);
    let [b, a] = bell(1000.0, 1.0, 6.0, rate);
    // And without the formula: the low-pass passes what's steady, the bell is its dial at its centre.
    let [low_too, bell_too] = [
        [
            "response | at_hz = 0.001 | value = 0, tol = 0.001",
            "phase | at_hz = 0.001 | value = 0, tol = 0.01",
        ],
        ["response | at_hz = 1000 | value = 6, tol = 0.001", "phase | at_hz = 1000 | value = 0, tol = 0.01"],
    ];
    for (of, (b, a), by_eye) in
        [("a one-pole low-pass", low, low_too), ("a bell of 6 dB at 1 kHz", (b, a), bell_too)]
    {
        let hz = [40.0, 500.0, 1000.0, 5000.0, 16_000.0];
        let [gain, phase, late] = [0, 1, 2].map(|w| points(w, &b, &a, &hz, rate));
        t.read(
            of,
            || filter(&b, &a),
            &[
                &format!("response | | curve = [{gain}], tol = 0.001"),
                &format!("response | method = \"stepped\" | curve = [{gain}], tol = 0.001"),
                &format!("response | method = \"sweep\" | curve = [{gain}], tol = 0.1"),
                &format!("phase | | curve = [{phase}], tol = 0.01"),
                &format!("phase | method = \"stepped\" | curve = [{phase}], tol = 0.01"),
                &format!("group_delay | | curve = [{late}], tol = 0.1"),
                by_eye[0],
                by_eye[1],
            ],
        );
    }
}

/// Curves with no memory, on a tone of `amp`: the harmonics are trigonometry's.
fn curves(t: &mut Table) {
    let (a, amp) = (0.1, 0.5f64);
    let at = format!("at_dbfs = {}", db(amp));
    let second = db(a * amp / 2.0);
    // 19 and 20 kHz at a quarter each, so their difference is a·A1·A2, against the two together.
    let apart = db(a * 0.25 * 0.25 / (2.0f64 * 0.25 * 0.25).sqrt());
    t.read(
        "x + x²/10",
        || each(move |x, _| x + a * x * x),
        &[
            &format!("harmonic | {at}, harmonic = 2 | value = {second}, tol = 0.001"),
            &format!("harmonic | {at}, harmonic = 3 | max = -190"),
            &format!("thd | {at} | value = {second}, tol = 0.001"),
            &format!("thd_n | {at} | value = {second}, tol = 0.001"),
            &format!("dc | {at} | value = {}, tol = 1e-9", a * amp * amp / 2.0),
            &format!("imd | {at}, at_hz = 1000 | value = {apart}, tol = 0.001"),
            "linear | | holds = false",
            "time_invariant | | holds = true",
        ],
    );
    let bent = |x: f64| x - x * x * x / 3.0;
    let first = amp - amp.powi(3) / 4.0;
    let third = db(amp.powi(3) / 12.0 / first);
    let drawn: String = [-0.9, -0.5, 0.3, 0.6].map(|x| format!("[{x}, {}],", bent(x))).concat();
    t.read(
        "x − x³/3",
        || each(move |x, _| bent(x)),
        &[
            &format!("gain | {at} | value = {}, tol = 0.001", db(first / amp)),
            &format!("harmonic | {at}, harmonic = 3 | value = {third}, tol = 0.001"),
            &format!("harmonic | {at}, harmonic = 2 | max = -190"),
            &format!("even_odd | {at} | max = -150"),
            &format!("transfer | | curve = [{drawn}], tol = 1e-5"),
            "hysteresis | | max = 1e-9",
        ],
    );
    let balance = db((a * amp * amp / 2.0) / (amp.powi(3) / 12.0));
    t.read(
        "x + x²/10 − x³/3",
        || each(move |x, _| bent(x) + a * x * x),
        &[&format!("even_odd | {at} | value = {balance}, tol = 0.1")],
    );
}

/// A hard clip driven so hard it's a square wave: every odd harmonic, one over its number, folded
/// where the rate puts it.
fn folded(t: &mut Table) {
    let (of, rate) = ("a square made of 18 kHz", t.rate as f64);
    // 18 kHz, but where the folded harmonics can't land on each other.
    let hz = analyze_testkit::signal::telling(18_000.0, (0.2 * rate).round() as usize, t.rate);
    let fold = |f: f64| (f - rate * (f / rate).round()).abs();
    let loudest = |below: f64| {
        let mut made = (3..200).step_by(2).map(|k| (k as f64, fold(k as f64 * hz)));
        made.find(|(k, f)| k * hz > rate / 2.0 && *f < below).expect("one of a hundred")
    };
    let make = || each(|x: f64, _| 1e6 * x.clamp(-1e-6, 1e-6));
    let tone = "at_hz = 18000, at_dbfs = 0";
    // The loudest, then the loudest under that one, and again.
    let mut below = rate;
    for _ in 0..3 {
        let (k, at) = loudest(below);
        let under = if below < rate { format!(", below_hz = {below}") } else { String::new() };
        let line = format!("aliasing | {tone}{under} | value = {}, tol = 0.1", -db(k));
        let found = t.read(of, make, &[&line]).outcomes[0].note("product_hz").unwrap_or(f64::NAN);
        let (want, got) = (format!("{at:.0} Hz"), format!("{found:.3} Hz"));
        t.also(of, &format!("where harmonic {k} lands"), &want, got, (found - at).abs() < 1e-6);
        below = at - 1.0;
    }
}

fn dynamics(t: &mut Table) {
    let rate = t.rate;
    let of = "4:1 over −20 dBFS, at once";
    t.read(
        of,
        || comp(rate, 0.0, 1000.0),
        &[
            "static_curve | | curve = [[-60, -60], [-20, -20], [-12, -18], [0, -15]], tol = 0.01",
            "threshold | | value = -20, tol = 0.1",
            "ratio | | value = 4, tol_pct = 1",
            "knee | | value = 0, tol = 0.5",
            "linear | | holds = false",
        ],
    );
    let time = |on: &str, m: &str, ms: f64| {
        let tol = (1000.0 / rate as f64).max(0.01 * ms);
        format!("{m} | probe = \"{on}\" | value = {ms}, tol = {tol}")
    };
    for (of, ms) in [("the same, led by 2 ms", 2.0), ("the same, led by 20 ms", 20.0)] {
        let tau = ms / 1000.0;
        // −30 to −6: 10.5 dB taken in the end, and all but the first sample's share still to come.
        let over = 10.5 * exp(-1.0 / (tau * rate as f64));
        t.read(
            of,
            || comp(rate, tau, 0.0),
            &[
                &time("dc-step", "attack", ms),
                &time("dc-step", "release", ms),
                &format!("overshoot | probe = \"dc-step\" | value = {over}, tol = 0.01"),
            ],
        );
    }
    // On a tone its detector takes a quarter cycle to see a step: 0.25 ms, near enough for 20.
    t.read(
        "the same, led by 20 ms",
        || comp(rate, 0.020, 1000.0),
        &[&time("bursts", "attack", 20.0), &time("bursts", "release", 20.0)],
    );
}

fn movement(t: &mut Table) {
    let rate = t.rate;
    let r = rate as f64;
    t.read(
        "a gain that swings 6 dB each way at 2 Hz",
        || each(move |x, k| x * level(6.0 * sin(TAU * 2.0 * k as f64 / r))),
        &[
            "tremolo_rate | | value = 2, tol_pct = 1",
            "tremolo_depth | | value = 12, tol_pct = 2",
            "vibrato_depth | | max = 0.05",
            "time_invariant | | holds = false",
            "linear | | holds = true",
        ],
    );
    let slope = TAU * 0.5 * 0.001;
    let cents = 1200.0 * log2((1.0 + slope) / (1.0 - slope));
    t.read(
        "a delay that swings 1 ms each way at 0.5 Hz",
        || vibrato(rate),
        &[
            "vibrato_rate | | value = 0.5, tol_pct = 1",
            &format!("vibrato_depth | | value = {cents}, tol_pct = 2"),
        ],
    );
}

/// An echo: what's heard comes back `d` samples later through `taps`, a sample apart, and again.
pub(crate) fn echo(d: usize, taps: [f64; 3]) -> Each<impl FnMut(f64, usize) -> f64 + Clone> {
    let n = d + 3;
    let mut line = vec![0.0; n];
    each(move |x, k| {
        let y = x + (0..3).map(|t| taps[t] * line[(k + n - d - t) % n]).sum::<f64>();
        line[k % n] = y;
        y
    })
}

/// The left turned down a little and the right up: a tenth of the middle goes to the side.
struct Lean;

impl Unit for Lean {
    fn process(&mut self, _: &mut [f64]) {}
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        l.iter_mut().for_each(|v| *v *= 0.9);
        r.iter_mut().for_each(|v| *v *= 1.1);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// What the packs' own measures read: rounding, a hold's images, a ring, two channels and an echo.
fn kinds(t: &mut Table) {
    let r = t.rate as f64;
    for (of, bits) in [("rounded to 8 bits", 8), ("rounded to 12 bits", 12)] {
        let steps = (1u32 << (bits - 1)) as f64;
        let check = format!("bits | | value = {bits}, tol = 0.05");
        t.read(of, || each(move |x: f64, _| (x * steps).round() / steps), &[&check]);
    }

    // Six samples held of each six: at `f` the hold is sin(6w) / 6 sin(w), w = πf / rate, and it makes
    // the tone again either side of every sixth of the rate.
    let held = || {
        let mut was = 0.0;
        each(move |x, k| {
            if k % 6 == 0 {
                was = x;
            }
            was
        })
    };
    let image = |f: f64| {
        let w = TAU / 2.0 * f / r;
        format!("[{f}, {}],", db((sin(6.0 * w) / (6.0 * sin(w))).abs()))
    };
    let at: String = [1000.0, r / 6.0 - 1000.0, r / 6.0 + 1000.0, r / 3.0 + 1000.0].map(image).concat();
    t.read(
        "held six samples at a time",
        held,
        &[
            &format!("product | | curve = [{at}], tol = 0.001"),
            "product | at_hz = 2000 | max = -170",
            "time_invariant | | holds = false",
        ],
    );
    t.read(
        "times a cosine of 300 Hz",
        || each(move |x, k| x * cos(TAU * 300.0 * k as f64 / r)),
        &[
            &format!("product | | curve = [[700, {0}], [1300, {0}]], tol = 0.001", db(0.5)),
            "product | at_hz = 1000 | max = -170",
            &format!("product | at_hz = 2300, tone_hz = 2000 | value = {}, tol = 0.001", db(0.5)),
        ],
    );
    // Eight seconds from a half: sixteen whole swings, and it turns at the top and bottom of each.
    let swing = |by: f64| move || each(move |x, k| x * level(by * sin(TAU * 2.0 * k as f64 / r)));
    t.read("a gain that swings 6 dB each way at 2 Hz", swing(6.0), &["chatter | | value = 32, tol = 0"]);
    t.read("one that swings 0.4 dB each way", swing(0.4), &["chatter | | value = 0, tol = 0"]);
    t.read(
        "a tone of its own, half of full scale",
        || each(move |_, k| 0.5 * sin(TAU * 997.0 * k as f64 / r)),
        &[&format!("loudest | | value = {}, tol = 0.05", db(0.5))],
    );

    t.read(
        "the left down a tenth and the right up",
        || Lean,
        &[
            "side | | value = -20, tol = 0.01",
            "null | | value = -20, tol = 0.01",
            &format!("balance | | value = {}, tol = 0.01", db(0.9 / 1.1)),
        ],
    );
    t.read("37 samples late", || delay(37), &["null | | max = -190", "side | | max = -160"]);
    let half = db(0.5);
    t.read("a gain of a half", || each(|x, _| 0.5 * x), &[&format!("null | | value = {half}, tol = 0.01")]);

    // A tenth of a second, half of it back each time: the ninth repeat is the last over a thousandth.
    let d = (r / 10.0) as usize;
    let list = |each: &dyn Fn(f64) -> f64| -> String {
        [1.0, 2.0, 5.0].iter().map(|n| format!("[{n}, {}],", each(*n))).collect()
    };
    t.read(
        "an echo, half as loud each time",
        || echo(d, [0.5, 0.0, 0.0]),
        &[
            &format!("repeat_time | | curve = [{}], tol = 0", list(&|n| n * d as f64)),
            &format!("repeat_level | | curve = [{}], tol = 0.001", list(&|n| n * half)),
            &format!("darkening | | curve = [[100, {half}], [15000, {half}]], tol = 0.01"),
            "tail | | value = 0.9, tol = 0.001",
        ],
    );
    // Through a quarter, a half and a quarter, a sample apart: cos² of half a turn's share of the rate.
    let dark = |f: f64| {
        let c = cos(TAU / 2.0 * f / r);
        format!("[{f}, {}],", db(0.5 * c * c))
    };
    let dark = [100.0, 5000.0, 15_000.0].map(dark).concat();
    t.read(
        "an echo that darkens",
        || echo(d, [0.125, 0.25, 0.125]),
        &[
            &format!("repeat_time | | curve = [{}], tol = 0", list(&|n| n * (d + 1) as f64)),
            &format!("repeat_level | | curve = [[1, {}]], tol = 0.001", db(0.5 * 0.375f64.sqrt())),
            &format!("darkening | | curve = [{dark}], tol = 0.01"),
            &format!("darkening | repeat = 3 | curve = [{dark}], tol = 0.01"),
        ],
    );
}

/// What moves a sound, wears it or changes its pitch, and an ess's times.
fn moved(t: &mut Table) {
    let (rate, r) = (t.rate, t.rate as f64);
    // A sound and itself 48 samples later: nothing's left at each odd multiple of a 96th of the rate.
    let comb = |by: f64| {
        let mut past = [0.0; 48];
        each(move |x, k| x + by * std::mem::replace(&mut past[k % 48], x))
    };
    let dips =
        (0..48).map(|k| (2 * k + 1) as f64 * r / 96.0).filter(|f| (20.0..0.45 * r).contains(f)).count();
    t.read("a sound and itself later", move || comb(1.0), &[&format!("notches | | value = {dips}, tol = 0")]);
    // 1.5 over 0.5 is 9.5 dB.
    t.read("the same at half", move || comb(0.5), &["notches | | value = 0, tol = 0"]);

    // The speed goes 2πfA each way, and its RMS is that over √2.
    for (of, by, hz) in [("a slow wander, 2 Hz", 2e-4, 2.0), ("a quick one, 40 Hz", 1e-5, 40.0)] {
        let pct = 100.0 * TAU * hz * by / 2f64.sqrt();
        let (this, other) = if hz < 6.0 { ("wow", "flutter") } else { ("flutter", "wow") };
        t.read(
            of,
            || wobble(rate, by, hz),
            &[&format!("{this} | | value = {pct}, tol_pct = 0.9"), &format!("{other} | | max = 0.001")],
        );
    }
    t.read(
        "a quiet tone of its own",
        || each(move |x, k| x + 0.001 * sin(TAU * 1000.0 * k as f64 / r)),
        &["noise_band | at_hz = 1000 | value = -60, tol = 0.001", "noise_band | at_hz = 4000 | max = -150"],
    );
    let quarter = rate as usize / 4;
    t.read(
        "a click every quarter second",
        || each(move |x, k| if k % quarter == quarter / 2 { x + 0.02 } else { x }),
        &["crackle | | value = 4, tol = 0"],
    );

    let down = 1200.0 * log2(0.75);
    let list: String = [55.0, 110.0, 220.0, 440.0, 880.0, 1760.0].map(|f| format!("[{f}, {down}],")).concat();
    t.read(
        "a tape at three quarters",
        || slowed(0.75),
        &[
            &format!("shift | | curve = [{list}], tol = 0.1"),
            &format!("formant | | value = {down}, tol = 20"),
            "length | | value = 1, tol = 0",
        ],
    );
    t.read(
        "a gain of a half, its pitch",
        || each(|x, _| 0.5 * x),
        &["shift | | curve = [[55, 0], [1760, 0]], tol = 0.1", "formant | | value = 0, tol = 0.001"],
    );
    // Sung higher, its resonance where it was.
    let sung = analyze_testkit::signal::sung(82.5, 1000.0, 300.0, 0.1, 2 * rate as usize, rate);
    t.read(
        "sung a fifth higher",
        || {
            let sung = sung.clone();
            each(move |_, k| sung.get(k).copied().unwrap_or(0.0))
        },
        &["formant | | value = 0, tol = 20"],
    );

    // It knows when the ess is on: a second, then half a second in each second and a half.
    let on = move |k: usize| (k % (3 * rate as usize / 2)) >= rate as usize && k < 9 * rate as usize / 2;
    let led = |up: f64, back: f64| {
        let mut gr = 0.0;
        each(move |x, k| {
            let (want, tau) = if on(k) { (6.0, up) } else { (0.0, back) };
            gr = want + exp(-1.0 / (tau * r)) * (gr - want);
            x * level(-gr)
        })
    };
    t.read(
        "6 dB off an ess, led by 20 ms and let go in 50",
        move || led(0.020, 0.050),
        &[
            "attack | probe = \"ess\" | value = 20, tol_pct = 1",
            "release | probe = \"ess\" | value = 50, tol_pct = 1",
        ],
    );
}

/// What the gates and the rigs are there to catch, and noise that's the same twice.
fn faults(t: &mut Table) {
    let rate = t.rate;
    let r = rate as usize;

    let of = "a hiss at −80 dBFS";
    let rms = level(-80.0) / 2f64.sqrt();
    let heard = |seed: u64| {
        let mut x = vec![0.0; 2 * r];
        hiss(rms, seed).process(&mut x);
        x
    };
    // Its own second, squared and summed; a full-scale sine's RMS is 0 dB.
    let second = &heard(5)[r / 2..r / 2 + r];
    let known = db((2.0 * second.iter().map(|v| v * v).sum::<f64>() / r as f64).sqrt());
    t.read(
        of,
        || hiss(rms, 5),
        &[&format!("self_noise | | value = {known}, tol = 0.001"), "deterministic | | holds = true"],
    );
    let alike = |is: bool| if is { "alike" } else { "not alike" }.to_string();
    for (seeds, want) in [([5, 5], true), ([5, 6], false)] {
        let is = same(&heard(seeds[0]), &heard(seeds[1]));
        t.also(of, &format!("seeds {} and {}", seeds[0], seeds[1]), &alike(want), alike(is), is == want);
    }

    let of = "a click at sample 70001";
    let clicks = || each(|x, k| if k == 70_001 { x + 0.02 } else { x });
    let found = t.read(of, clicks, &["clicks | | value = 1, tol = 0"]);
    let at = found.outcomes[0].note("first_at_sample").unwrap_or(f64::NAN);
    t.also(of, "where", "70001", at.to_string(), at == 70_001.0);

    let of = "a click as it's set for the hundredth time";
    // Set once before the tone starts, then every 2 ms from a quarter second in.
    let when = r / 4 + 98 * (0.002 * rate as f64) as usize;
    let x = faded(sine(rigs::HELD_HZ, level(-12.0), rigs::held_key_len(rate), rate), r / 50);
    let set = |u: &mut ClicksWhenSet, _: f64| u.0 += 1;
    let held = rigs::try_held_key(&x, 4000.0, || ClicksWhenSet(0), set, |_, _| {}, rate, &[0.0], &[]);
    let got = held.check().err().unwrap_or("nothing found".into());
    t.also(of, "a held key", &format!("a step at sample {when}"), got, held.at == Some(when));

    let of = "not a number at −300 dBFS";
    let gates =
        t.read(of, nan_when_quiet, &["finite | | holds = false"]).ran().expect("a process").gates.clone();
    let named = gates.finite.said.contains("−300 dBFS");
    t.also(of, "the probe it's named for", "−300 dBFS", gates.finite.said, named);
}

/// Checks a line each on a finished sound, `measure | keys | expect` as [`plan`] has them, with `print`
/// what its `[print]` says.
pub(crate) fn print_plan(print: &str, checks: &[&str]) -> PrintPlan {
    let text = format!("schema = 1\nname = \"a test\"\n[print]\n{print}\n{}", written(checks));
    PrintPlan::from_toml(&text).unwrap_or_else(|e| panic!("{e}"))
}

/// A finished sound's plain measures (`../dexter-family/BRIEF-assay-prints.md`, section 7).
fn prints(t: &mut Table) {
    let (rate, r) = (t.rate, t.rate as f64);
    let second = rate as usize;

    let of = "a sine of a half, its top between the samples";
    // An eighth of the rate, a sample to either side of the top. Read at four or five times the rate, it's
    // still to be found between two of those, by 4.5 degrees at the most: 0.027 dB.
    let top = |k: usize| 0.5 * cos(TAU / 8.0 * (k as f64 + 0.5));
    let x = faded((0..second / 2).map(top).collect(), second / 100);
    let peak = format!("peak | | value = {}, tol = 1e-9", db(0.5 * cos(PI / 8.0)));
    t.judged(of, &[&x], "", &[&peak, &format!("true_peak | | value = {}, tol = 0.05", db(0.5))]);

    let full = sine(997.0, 1.0, 2 * second, rate);
    let none = vec![0.0; full.len()];
    // BS.1770-4: −3.01 LUFS in one channel, and the channels are summed.
    let one =
        ["loudness | | value = -3.01, tol = 0.005", "loudness | channel = 1 | value = -3.01, tol = 0.005"];
    t.judged("a full 997 Hz sine, in one channel of two", &[&full, &none], "", &one);
    let of = "a full 997 Hz sine, in both channels";
    t.judged(of, &[&full, &full], "", &["loudness | | value = 0, tol = 0.005"]);
    // Whole cycles, so the root of its mean square is what it is; and it's 0 as a sine's.
    let whole = ["level | | value = 0, tol = 1e-9", "length | | value = 2, tol = 0"];
    t.judged("a full 997 Hz sine", &[&full], "", &whole);
    let quiet = ["level | | value = -300, tol = 0", "peak | | max = -290"];
    t.judged("silence", &[&none], "", &quiet);
    let off: Vec<f64> = full.iter().map(|v| 0.5 * v + 0.01).collect();
    t.judged("a half of it and a hundredth", &[&off], "", &["dc | | value = 0.01, tol = 1e-12"]);

    let edge = second / 100;
    let mut x = vec![0.5; second];
    x[0] = 0.001;
    x[second - edge..].fill(-0.002);
    let ends = format!("ends | | value = {}, tol = 1e-9", db(0.002));
    let middle =
        format!("level | from_secs = 0.25, to_secs = 0.75 | value = {}, tol = 1e-9", db(0.5f64.sqrt()));
    let edges = ["begins | | value = -60, tol = 1e-9", &ends, &middle];
    t.judged("a sound with a loud middle", &[&x], "", &edges);

    // e^(−t/τ) is 40 dB down at τ·ln 100, and from any later time as much later.
    let tau = 0.1;
    let fade = |k: usize| exp(-(k as f64) / r / tau) * cos(TAU * 1000.0 * k as f64 / r);
    let x: Vec<f64> = (0..second).map(fade).collect();
    let down = tau * 100f64.ln();
    let falls = [
        format!("falls_by | by_db = 40 | value = {down}, tol = 0.001"),
        format!("falls_by | by_db = 40, from_secs = 0.25 | value = {down}, tol = 0.001"),
    ];
    t.judged("a fade of e", &[&x], "", &falls.each_ref().map(String::as_str));

    let of = "a tone with gaps of 5, 20 and 100 ms";
    let ms = |ms: usize| ms * second / 1000;
    let gaps = [Gap { at: ms(300), len: ms(20) }, Gap { at: ms(600), len: ms(100) }];
    let mut x = vec![0.5; second];
    for g in gaps.iter().chain(&[Gap { at: ms(100), len: ms(5) }, Gap { at: ms(950), len: second - ms(950) }])
    {
        x[g.at..g.at + g.len].fill(0.0);
    }
    let gone = "silences | under_dbfs = -60, over_secs = 0.01 | value = 2, tol = 0";
    let r = t.judged(of, &[&x], "", &[gone]);
    let found = &r.outcomes[0].places;
    let near = |a: f64, b: usize| (a * second as f64 - b as f64).abs() < 1e-6;
    let is = found.len() == 2 && found.iter().zip(gaps).all(|(f, g)| near(f.0, g.at) && near(f.1, g.len));
    t.also(of, "where", "300 and 600 ms", format!("{found:?}"), is);

    // In 32 bits, as a print's file is.
    let mut x: Vec<f64> = sine(440.0, 0.5, second / 10, rate).iter().map(|v| *v as f32 as f64).collect();
    t.judged("a sound", &[&x], "", &["finite | | holds = true"]);
    x[1234] = f32::NAN as f64;
    let r = t.judged("a sound, and no number put in", &[&x], "", &["finite | | holds = false"]);
    let at = r.outcomes[0].note("at_secs").map(|s| (s * second as f64).round());
    t.also("a sound, and no number put in", "where", "sample 1234", format!("{at:?}"), at == Some(1234.0));

    // `same_as` reads the other from a file, which the self-test doesn't write: what it's told by.
    let x = sine(440.0, 0.5, second / 10, rate);
    let mut bit = x.clone();
    bit[1000] = f64::from_bits(bit[1000].to_bits() ^ 1);
    for (what, y, want) in [("same_as", &x, true), ("same_as, one bit changed", &bit, false)] {
        let is = same(&x, y);
        t.also("a sound and a copy", what, &want.to_string(), is.to_string(), is == want);
    }
}

/// A note's pitch, and a band's level.
fn notes(t: &mut Table) {
    let (rate, r) = (t.rate, t.rate as f64);
    let n = rate as usize / 5;
    // A saw's harmonics to Nyquist, each one over its number, summed; nothing folds.
    let saw = |hz: f64| -> Vec<f64> {
        let mut x = vec![0.0; n];
        for h in (1..).take_while(|h| *h as f64 * hz < r / 2.0) {
            let part = sine(h as f64 * hz, 0.3 / h as f64, n, rate);
            x.iter_mut().zip(part).for_each(|(x, v)| *x += v);
        }
        x
    };
    for octave in 0..6 {
        let hz = 55.0 * (1 << octave) as f64;
        for (of, x) in [("a sine, A1 to A6", sine(hz, 0.5, n, rate)), ("a saw, A1 to A6", saw(hz))] {
            let report = judge(&print_plan("", &["pitch | | min = 1"]), &[&x], rate).expect("a sound");
            let got = report.outcomes[0].value.map_or(f64::NAN, |got| 1200.0 * log2(got / hz));
            t.near(of, &format!("pitch, from {hz} Hz"), "cents", got, 0.0, 5.0);
        }
    }

    let x = analyze_testkit::signal::twin((300.0, 0.5), (3000.0, 0.05), n, rate);
    let bands = [(100.0, 1000.0, 0.5), (1000.0, 10_000.0, 0.05)].map(|(low, high, want)| {
        format!("band | low_hz = {low}, high_hz = {high} | value = {}, tol = 0.1", db(want))
    });
    t.judged("two sines, 300 Hz and 3 kHz", &[&x], "", &bands.each_ref().map(String::as_str));
}

/// A print against the sound that went in, on noise (`../dexter-family/BRIEF-assay-prints.md`, step P4).
fn went_in(t: &mut Table) {
    let rate = t.rate;
    let n = 2 * rate as usize;
    let x = analyze_testkit::signal::noise(n, 0.2, 11);

    let of = "half of it upside down, 37 samples late, and a tenth of a second of nothing";
    let mut y = vec![0.0; n + rate as usize / 10];
    y[37..n + 37].iter_mut().zip(&x).for_each(|(y, x)| *y = -0.5 * x);
    let half = db(0.5);
    let checks = [
        format!("gain_against | | value = {half}, tol = 0.001"),
        format!("gain_against | from_secs = 0.5, to_secs = 0.75 | value = {half}, tol = 0.001"),
        format!("band_against | low_hz = 1000, high_hz = 2000 | value = {half}, tol = 0.001"),
        "length_against | | value = 0.1, tol = 0".into(),
    ];
    let r = t.against(of, &y, &x, &checks.each_ref().map(String::as_str));
    let [late, alike] = ["late_samples", "alike"].map(|w| r.outcomes[0].note(w).unwrap_or(f64::NAN));
    t.near(of, "how late", "samples", late, 37.0, 0.0);
    t.near(of, "what they have in common", "of 1", alike, -1.0, 1e-9);

    // White, so what's left of a band is the mean of the filter's own power across it.
    let low = ([0.2, 0.0, 0.0], [1.0, -0.8, 0.0]);
    let [b, a] = bell(1000.0, 1.0, 6.0, rate);
    for (of, (b, a)) in
        [("noise through a one-pole low-pass", low), ("noise through a bell of 6 dB at 1 kHz", (b, a))]
    {
        let checks =
            [(100.0, 200.0), (900.0, 1100.0), (3000.0, 3500.0), (10_000.0, 12_000.0)].map(|(from, to)| {
                const PARTS: usize = 200;
                let hz = |k: usize| from + (to - from) * (k as f64 + 0.5) / PARTS as f64;
                let power: f64 = (0..PARTS).map(|k| level(answer(&b, &a, hz(k), rate)[0]).powi(2)).sum();
                let want = db((power / PARTS as f64).sqrt());
                format!("band_against | low_hz = {from}, high_hz = {to} | value = {want}, tol = 0.5")
            });
        let mut y = x.clone();
        filter(&b, &a).process(&mut y);
        t.against(of, &y, &x, &checks.each_ref().map(String::as_str));
    }
}

/// Ticks in a sound that moves.
fn stands_out(t: &mut Table) {
    let (rate, r) = (t.rate, t.rate as f64);
    let n = 2 * rate as usize;
    let read = |x: &[f64]| measure::ticks(x, rate).expect("a rate it takes, and numbers");

    // What a fault reads by the high-pass, through the cookbook's own coefficients four times.
    let (w, half) = (TAU * 14_000.0 / r, 0.5f64.sqrt());
    let (c, a0) = (cos(w), 1.0 + sin(w) * half);
    let b = [0.5 * (1.0 + c) / a0, -(1.0 + c) / a0, 0.5 * (1.0 + c) / a0];
    let a = [1.0, -2.0 * c / a0, (1.0 - sin(w) * half) / a0];
    let through = |mut x: Vec<f64>| {
        (0..4).for_each(|_| filter(&b, &a).process(&mut x));
        measure::peak(&x)
    };
    let (sample, step) = (through(analyze_testkit::signal::impulse(500, 0, 1.0)), through(vec![1.0; 500]));

    let of = "a sample out of place, in silence";
    let at = rate as usize / 2;
    let x = analyze_testkit::signal::impulse(n, at, 0.1);
    let found = read(&x);
    t.judged(of, &[&x], "", &["ticks | down_to_dbfs = -50 | value = 1, tol = 0"]);
    let start = format!("start_ticks | | value = {}, tol = 1e-6", db(0.1 * sample));
    let of_a_start = ["ticks | down_to_dbfs = -50 | value = 0, tol = 0", &start];
    t.judged("the same, a start there", &[&x], "starts = { at_secs = [0.5] }", &of_a_start);
    t.near(of, "the hidden level, away from it", "dBFS", db(found.hidden[100]), db(1e-4 / step), 1e-6);

    // A chord and a saw, 100 Hz and its harmonics to Nyquist, each with a slow swell on it.
    let swell = |k: usize| 0.6 + 0.4 * sin(TAU * 1.5 * k as f64 / r);
    let mut chord = vec![0.0; n];
    for (hz, amp) in [(110.0, 0.4), (554.4, 0.2), (3000.0, 0.05), (12_000.0, 0.01)] {
        chord.iter_mut().zip(sine(hz, amp, n, rate)).for_each(|(x, v)| *x += v);
    }
    let cycle: Vec<f64> = {
        let len = rate as usize / 100;
        let mut x = vec![0.0; len];
        for h in 1..len / 2 {
            x.iter_mut().zip(sine(100.0 * h as f64, 0.3 / h as f64, len, rate)).for_each(|(x, v)| *x += v);
        }
        x
    };
    let saw = (0..n).map(|k| cycle[k % cycle.len()]).collect();
    for (of, x) in [("a sum of sines", chord), ("a saw", saw)] {
        let x: Vec<f64> = x.iter().enumerate().map(|(k, v)| v * swell(k)).collect();
        let x = faded(x, rate as usize / 50);
        let clean = read(&x);
        t.near(of, "ticks, as it is", "found", clean.found.len() as f64, 0.0, 0.0);
        // Three at a time, far enough apart to be on their own; each 0.1 dB over what might not be found.
        for (kind, back) in [("a sample moved", 1), ("a step", rate as usize / 50)] {
            let (mut found, mut other) = (0, 0);
            for turn in 0..8 {
                let at = [0, 1, 2].map(|k| rate as usize / 10 + turn * 1777 + k * n * 3 / 10);
                let mut y = x.clone();
                for (k, at) in at.into_iter().enumerate() {
                    let ms = at * 1000 / rate as usize;
                    let by = level(0.1) * clean.hidden[ms].max(clean.hidden[ms + 1]);
                    let by = if k % 2 == 0 { by } else { -by };
                    let after = y[at..at + back].iter_mut().enumerate();
                    after.for_each(|(k, v)| *v += by * (1.0 - k as f64 / back as f64));
                }
                for tick in read(&y).found {
                    let is = at.iter().any(|at| tick.at >= *at && tick.at - at < rate as usize / 1000);
                    if is { found += 1 } else { other += 1 }
                }
            }
            t.near(of, &format!("ticks, {kind} at 24 places"), "found", found as f64, 24.0, 0.0);
            t.near(of, &format!("ticks, {kind}, and elsewhere"), "found", other as f64, 0.0, 0.0);
        }
    }

    let of = "a dropout of 20 ms";
    let mut x = sine(100.0, 0.5, n, rate);
    let gap = n / 3 + rate as usize / 400..n / 3 + rate as usize / 400 + rate as usize / 50;
    x[gap.clone()].fill(0.0);
    let ends: Vec<usize> = read(&faded(x, rate as usize / 50)).found.iter().map(|t| t.at).collect();
    let is = ends.len() == 2
        && ends.iter().zip([gap.start, gap.end]).all(|(at, end)| at.wrapping_sub(end) < rate as usize / 1000);
    t.also(of, "ticks at both its edges", &format!("{gap:?}"), format!("{ends:?}"), is);
}
