//! The engine on processes that are a few lines of arithmetic, so what each should read is known
//! without it. assay's whole self-test (its brief, section 9) is session C's.

use super::*;
use analyze_testkit::rigs::Unit;
use core_units::{db_to_gain as level, gain_to_db as db};
use std::f64::consts::TAU;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

/// A process made of what it does to a sample, given that sample's number; the right channel has a
/// copy of its own.
struct Each<F>(F, F, usize);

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

fn each<F: FnMut(f64, usize) -> f64 + Clone>(f: F) -> Each<F> {
    Each(f.clone(), f, 0)
}

/// `line`s of TOML as checks, each `measure | keys | expect`.
fn plan(rate: u32, checks: &[&str]) -> Plan {
    let mut text = format!("schema = 1\nname = \"a test\"\nrate = {rate}\nceiling_dbfs = 0\n");
    for c in checks {
        let [measure, keys, expect] = c.split('|').map(str::trim).collect::<Vec<_>>()[..] else {
            panic!("{c}")
        };
        let keys = keys.replace(", ", "\n");
        text += &format!("[[check]]\nmeasure = \"{measure}\"\n{keys}\nexpect = {{ {expect} }}\n");
    }
    Plan::from_toml(&text).unwrap()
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
fn a_gain_is_its_figure_everywhere() {
    for rate in RATES {
        let r = passes(
            rate,
            || each(|x, _| 0.5 * x),
            &[
                "response | | curve = [[20, -6.0206], [997, -6.0206], [20000, -6.0206]], tol = 0.0001",
                "response | method = \"stepped\" | curve = [[20, -6.0206], [1000, -6.0206]], tol = 0.0001",
                "response | method = \"sweep\" | curve = [[40, -6.0206], [16000, -6.0206]], tol = 0.1",
                "phase | | curve = [[20, 0], [20000, 0]], tol = 0.01",
                "group_delay | at_hz = 1000 | value = 0, tol = 0.001",
                "latency | | value = 0, tol = 0",
                "gain | | curve = [[-120, -6.0206], [0, -6.0206]], tol = 0.001",
                "gain | probe = \"level-steps\" | curve = [[-80, -6.0206], [0, -6.0206]], tol = 0.001",
                "thd | at_dbfs = 0 | max = -190",
                "thd_n | at_dbfs = 0 | max = -190",
                "aliasing | | max = -190",
                "imd | | max = -190",
                "imd | probe = \"twin-smpte\" | max = -190",
                "dc | at_dbfs = 0 | value = 0, tol = 1e-10",
                "hysteresis | | max = 1e-9",
                "transfer | | curve = [[-0.9, -0.45], [0, 0], [0.5, 0.25]], tol = 1e-9",
                "peak | at_dbfs = -6 | value = -12.0206, tol = 0.001",
                "crest | at_dbfs = -6 | value = 3.0103, tol = 0.001",
                "true_peak | at_dbfs = -6 | value = -12.0206, tol = 0.05",
                "loudness | probe = \"tones\", at_dbfs = 0 | value = -9.03, tol = 0.05",
                "self_noise | | max = -190",
                "clicks | | max = 0",
                "crosstalk | | max = -150",
                "balance | | value = 0, tol = 1e-9",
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
        assert_eq!((r.exit_code(), r.gates.samples), (0, Some(0.0)));
    }
}

/// A line of `n` samples.
fn delay(n: usize) -> impl FnMut(f64, usize) -> f64 + Clone {
    let mut line = vec![0.0; n];
    move |x, k| std::mem::replace(&mut line[k % n], x)
}

#[test]
fn a_delay_is_as_late_as_it_is_and_whats_timed_is_lined_up_by_it() {
    passes(
        48_000,
        || each(delay(37)),
        &[
            "latency | | value = 37, tol = 0",
            "group_delay | at_hz = 5000 | value = 37, tol = 1e-6",
            // A turn back from −277.5°.
            "phase | at_hz = 1000 | value = 82.5, tol = 1e-6",
            "phase | at_hz = 1000, method = \"stepped\" | value = 82.5, tol = 1e-6",
            "hysteresis | | max = 1e-9",
            "transfer | | curve = [[0.5, 0.5]], tol = 1e-9",
        ],
    );
    // Half a sample more: known, and not to be lined up.
    let half = || {
        each({
            let (mut a, mut b) = (0.0, 0.0);
            move |x, _| {
                let y = 0.5 * (a + b);
                (b, a) = (a, x);
                y
            }
        })
    };
    passes(48_000, half, &["latency | | value = 1.5, tol = 0.001"]);
    invalid(half, "hysteresis | | max = 1", "can't be lined up");
}

#[test]
fn a_filter_is_its_formula_by_all_three_methods() {
    let one: f64 = 0.8;
    let low = || {
        each({
            let mut y = 0.0;
            move |x, _| {
                y = (1.0 - one) * x + one * y;
                y
            }
        })
    };
    let mut points = [String::new(), String::new()];
    for hz in [40.0, 1000.0, 5000.0, 16_000.0] {
        let w = TAU * hz / 48_000.0;
        let (re, im) = (1.0 - one * sin_cos(w).1, one * sin_cos(w).0);
        points[0] += &format!("[{hz:?}, {}],", db((1.0 - one) / (re * re + im * im).sqrt()));
        points[1] += &format!("[{hz:?}, {}],", -im.atan2(re).to_degrees());
    }
    let [gain, phase] = points;
    passes(
        48_000,
        low,
        &[
            &format!("response | | curve = [{gain}], tol = 0.001"),
            &format!("response | method = \"stepped\" | curve = [{gain}], tol = 0.001"),
            &format!("response | method = \"sweep\" | curve = [{gain}], tol = 0.1"),
            &format!("phase | | curve = [{phase}], tol = 0.01"),
            &format!("phase | method = \"stepped\" | curve = [{phase}], tol = 0.01"),
        ],
    );
}

fn sin_cos(w: f64) -> (f64, f64) {
    (w.sin(), w.cos())
}

#[test]
fn a_curve_makes_the_harmonics_it_should_and_an_impulse_is_refused_on_it() {
    let (a, amp) = (0.1, 0.5f64);
    let square = move || each(move |x, _| x + a * x * x);
    let third = db((amp.powi(3) / 12.0) / (amp - amp.powi(3) / 4.0));
    let at = format!("at_dbfs = {}", db(amp));
    for rate in RATES {
        passes(
            rate,
            square,
            &[
                &format!("harmonic | {at}, harmonic = 2 | value = {}, tol = 0.001", db(a * amp / 2.0)),
                &format!("harmonic | {at}, harmonic = 3 | max = -190"),
                &format!("thd | {at} | value = {}, tol = 0.001", db(a * amp / 2.0)),
                &format!("dc | {at} | value = {}, tol = 1e-9", a * amp * amp / 2.0),
                "linear | | holds = false",
                "time_invariant | | holds = true",
                // 19 and 20 kHz at a quarter each: their difference is a/16.
                &format!(
                    "imd | {at}, at_hz = 1000 | value = {}, tol = 0.001",
                    db(a / 16.0 / (2.0f64 / 16.0).sqrt())
                ),
            ],
        );
        passes(
            rate,
            || each(|x, _| x - x * x * x / 3.0),
            &[
                &format!("harmonic | {at}, harmonic = 3 | value = {third}, tol = 0.001"),
                &format!("even_odd | {at} | max = -150"),
                "hysteresis | | max = 1e-9",
                "transfer | | curve = [[-0.9, -0.657], [0.3, 0.291], [0.6, 0.528]], tol = 1e-5",
            ],
        );
    }
    let gain = "response | at_hz = 1000";
    invalid(square, &format!("{gain}, method = \"impulse\" | range = [-1, 1]"), "that's linear");
    invalid(square, "group_delay | at_hz = 1000 | range = [-1, 1]", "that's linear");
    // Unsaid, it's read a tone at a time, and says so.
    let r = run(&plan(48_000, &[&format!("{gain} | value = 0, tol = 0.001")]), square);
    r.must_pass();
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

/// A compressor of plain arithmetic: 4:1 over −20 dBFS, hard, its gain in dB led by a one-pole of
/// `tau` seconds (at once, for 0). It knows the tone it hears, 1 kHz or none, so its detector reads the
/// tone's level at once, from two samples a quarter cycle apart, and never ripples.
fn comp(rate: u32, tau: f64, hz: f64) -> impl Fn() -> Each<Box<dyn CloneFn>> {
    move || {
        let d = if hz > 0.0 { (rate as f64 / hz / 4.0).round() as usize } else { 0 };
        let w = TAU * hz * d as f64 / rate as f64;
        let p = if tau > 0.0 { (-1.0 / (tau * rate as f64)).exp() } else { 0.0 };
        let mut past = vec![0.0; d + 1];
        let mut gr = 0.0;
        let f = move |x: f64, k: usize| {
            past[k % (d + 1)] = x;
            let b = past[(k + 1) % (d + 1)];
            let a = if d == 0 {
                x.abs()
            } else {
                ((x * x + b * b - 2.0 * x * b * w.cos()).max(0.0)).sqrt() / w.sin()
            };
            let want = 0.75 * (db(a.max(1e-15)) + 20.0).max(0.0);
            gr = want + p * (gr - want);
            x * level(-gr)
        };
        let f: Box<dyn CloneFn> = Box::new(f);
        Each(f.clone(), f, 0)
    }
}

trait CloneFn: FnMut(f64, usize) -> f64 {
    fn copy(&self) -> Box<dyn CloneFn>;
}
impl<F: FnMut(f64, usize) -> f64 + Clone + 'static> CloneFn for F {
    fn copy(&self) -> Box<dyn CloneFn> {
        Box::new(self.clone())
    }
}
impl Clone for Box<dyn CloneFn> {
    fn clone(&self) -> Self {
        (**self).copy()
    }
}

#[test]
fn a_compressor_reads_its_curve() {
    for rate in RATES {
        passes(
            rate,
            comp(rate, 0.0, 1000.0),
            &[
                "static_curve | | curve = [[-60, -60], [-20, -20], [-12, -18], [0, -15]], tol = 0.01",
                "threshold | | value = -20, tol = 0.1",
                "ratio | | value = 4, tol_pct = 1",
                "knee | | value = 0, tol = 0.5",
                "linear | | holds = false",
            ],
        );
    }
}

#[test]
fn a_compressor_reads_its_times() {
    for rate in RATES {
        for ms in [2.0, 20.0] {
            let one_sample = 1000.0 / rate as f64;
            let near = |on: &str, m: &str| {
                format!("{m} | probe = \"{on}\" | value = {ms}, tol = {}", one_sample.max(0.01 * ms))
            };
            // On a tone its detector takes a quarter cycle to see a step: 0.25 ms, near enough for 20.
            if ms == 20.0 {
                let [a, r] = ["attack", "release"].map(|m| near("bursts", m));
                passes(rate, comp(rate, ms / 1000.0, 1000.0), &[&a, &r]);
            }
            // 10.5 dB of it still to come when the level goes up.
            let [a, r] = ["attack", "release"].map(|m| near("dc-step", m));
            passes(
                rate,
                comp(rate, ms / 1000.0, 0.0),
                &[&a, &r, "overshoot | probe = \"dc-step\" | value = 10.5, tol = 0.2"],
            );
        }
    }
}

#[test]
fn a_time_that_cant_be_read_is_said_to_be() {
    let burst = "| range = [0, 10000]";
    invalid(comp(48_000, 0.3, 1000.0), &format!("attack | {burst}"), "a longer loud_secs");
    invalid(comp(48_000, 0.0, 1000.0), &format!("attack | {burst}"), "quarter cycle");
    invalid(|| each(|x, _| x), &format!("release | {burst}"), "less than 0.1 dB");
    invalid(|| each(|x, _| x), "threshold | | range = [-80, 0]", "never bends");
    invalid(|| each(|x, _| x), "ratio | | range = [0, 80]", "never bends");
    // Squared in dB: no line under the knee to fit.
    invalid(|| each(|x, _| 9.0 * x.powi(3) + x), "ratio | | range = [0, 80]", "");
    let slow = "release | quiet_secs = 4, loud_secs = 3 | value = 300, tol_pct = 1";
    passes(48_000, comp(48_000, 0.3, 1000.0), &[slow]);
}

#[test]
fn what_moves_reads_its_rate_and_its_depth() {
    for rate in RATES {
        let r = rate as f64;
        let swing = move |hz: f64, k: usize| (TAU * hz * k as f64 / r).sin();
        passes(
            rate,
            || each(move |x, k| x * level(6.0 * swing(2.0, k))),
            &[
                "tremolo_rate | | value = 2, tol_pct = 1",
                "tremolo_depth | | value = 12, tol_pct = 2",
                "vibrato_depth | | max = 0.05",
                "time_invariant | | holds = false",
                "linear | | holds = true",
            ],
        );
        // A line read 5 ms back, moved 1 ms each way: between its samples, by a cubic.
        let vibrato = move || {
            each({
                let mut line = vec![0.0; 2048];
                move |x, k| {
                    line[k % 2048] = x;
                    let back = r * (0.005 + 0.001 * swing(0.5, k));
                    let (whole, t) = (back.floor() as usize, back.fract());
                    let at = |d: usize| line[(k + 2048 - d) % 2048];
                    let [a, b, c, d] = [at(whole - 1), at(whole), at(whole + 1), at(whole + 2)];
                    let (c1, c2) = (0.5 * (c - a), a - 2.5 * b + 2.0 * c - 0.5 * d);
                    b + t * (c1 + t * (c2 + t * (0.5 * (d - a) + 1.5 * (b - c))))
                }
            })
        };
        let slope: f64 = TAU * 0.5 * 0.001;
        let cents = 1200.0 * ((1.0 + slope) / (1.0 - slope)).log2();
        passes(
            rate,
            vibrato,
            &[
                "vibrato_rate | | value = 0.5, tol_pct = 1",
                &format!("vibrato_depth | | value = {cents}, tol_pct = 2"),
            ],
        );
        if rate == 48_000 {
            invalid(vibrato, "response | at_hz = 1000, method = \"sweep\" | min = -100", "a sweep is for");
            invalid(vibrato, "hysteresis | | max = 1", "latency isn't steady");
        }
    }
    invalid(|| each(|x, _| x), "tremolo_rate | | range = [0, 100]", "nothing moves");
}

/// `x` and a hiss of `rms`, from a hash of the sample's number.
fn hiss(rms: f64) -> impl Fn() -> Each<Box<dyn CloneFn>> {
    move || {
        let mut r = analyze_testkit::signal::Rng::new(5).next_u64();
        let f: Box<dyn CloneFn> = Box::new(move |x: f64, _| {
            r = analyze_testkit::signal::Rng::new(r).next_u64();
            let u = (r >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0;
            x + rms * 3f64.sqrt() * u
        });
        Each(f.clone(), f, 0)
    }
}

#[test]
fn a_reading_under_its_floor_passes_only_whats_over_the_floor() {
    // Hiss at −80 dBFS, a sine's level: about −117 in each 5 Hz bin.
    let noisy = hiss(level(-80.0) / 2f64.sqrt());
    passes(
        48_000,
        &noisy,
        &["self_noise | | value = -80, tol = 0.1", "harmonic | at_dbfs = 0, harmonic = 2 | max = -90"],
    );
    let o = one(48_000, &noisy, "gain | at_dbfs = -150 | value = 0, tol = 0.1");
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
fn a_click_is_counted_and_placed_and_a_unit_that_wavers_is_told() {
    let click = || each(|x, k| if k == 70_001 { x + 0.02 } else { x });
    let o = one(48_000, click, "clicks | | max = 0");
    assert_eq!((o.verdict, o.value), (Verdict::Fail, Some(1.0)), "{}", o.line());
    assert!(o.line().contains("first_at_sample 70001"), "{}", o.line());
    // Two fresh units that aren't alike.
    let made = std::cell::Cell::new(0.0);
    let wavers = || {
        made.set(made.get() + 1e-9);
        let a = made.get();
        each(move |x, _| x * (1.0 + a))
    };
    let r = run(&plan(48_000, &["deterministic | | holds = true"]), wavers);
    assert_eq!((r.exit_code(), r.gates.deterministic.ok), (1, false));
}

#[test]
fn a_unit_that_gives_no_number_is_named_for_what_did_it() {
    // Once it has heard a hundred quiet samples that aren't silence.
    let nan = || {
        each({
            let mut quiet = 0;
            move |x: f64, _| {
                quiet = if x != 0.0 && x.abs() < 1e-14 { quiet + 1 } else { 0 };
                if quiet > 100 { f64::NAN } else { x }
            }
        })
    };
    let r = run(&plan(48_000, &["finite | | holds = true", "gain | at_dbfs = -6 | value = 0, tol = 1"]), nan);
    assert!(!r.gates.finite.ok && r.gates.finite.said.contains("−300 dBFS"), "{:?}", r.gates.finite);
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
    assert!(says(&head.replace("1", "2")).contains("missing field `check`"));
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
