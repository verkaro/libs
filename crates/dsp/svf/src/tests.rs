//! Step S7's checks (`BRIEF-lunchbox-libs.md`). The responses are read by assay's engine.

use super::*;
use analyze_probe::Plan;
use analyze_testkit::rigs::{self, Unit};
use analyze_testkit::signal::{noise, sine};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

const RATE: u32 = 96_000;

fn coef(hz: f64, q: f64) -> Coef {
    Coef::new(synth_ladder::coef(hz, f64::from(RATE), 0.0), 1.0 / q)
}

type Pick = fn(Out) -> f64;
const WAYS: [(&str, Pick); 4] =
    [("low", |o| o.lp), ("band", |o| o.bp), ("high", |o| o.hp), ("notch", |o| o.notch)];

/// One way out of a filter standing still, for assay's engine.
struct Still {
    coef: Coef,
    mem: [Svf; 2],
    pick: Pick,
}

impl Still {
    fn new(coef: Coef, pick: Pick) -> Still {
        Still { coef, mem: [Svf::new(); 2], pick }
    }
}

impl Unit for Still {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = (self.pick)(self.mem[0].run(&self.coef, *v)));
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (mem, x) in self.mem.iter_mut().zip([l, r]) {
            x.iter_mut().for_each(|v| *v = (self.pick)(mem.run(&self.coef, *v)));
        }
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// Checks in TOML, run on one way out of a filter.
fn assayed(name: &str, rate: u32, coef: Coef, pick: Pick, checks: &str) {
    let text = format!("schema = 1\nname = \"{name}\"\nrate = {rate}\n{checks}");
    let report = analyze_probe::run(&Plan::from_toml(&text).unwrap(), || Still::new(coef, pick));
    report.outcomes.iter().for_each(|o| eprintln!("{name}: {}", o.line()));
    report.must_pass();
}

#[test]
fn a_butterworth_low_is_3_db_down_at_its_cutoff() {
    let want = 20.0 * libm::log10(FRAC_1_SQRT_2);
    for rate in [48_000, RATE] {
        for hz in [100.0, 1_000.0, 10_000.0] {
            let check = format!(
                "[[check]]\nmeasure = \"response\"\nexpect = {{ curve = [[{hz}, {want}]], tol = 0.01 }}\n"
            );
            let r = f64::from(rate);
            // Both ways a caller has of working `g` out.
            for g in [libm::tan(PI * hz / r), synth_ladder::coef(hz, r, 0.0)] {
                let coef = Coef::new(g, 1.0 / FRAC_1_SQRT_2);
                assayed(&format!("low at {hz} Hz, {rate}"), rate, coef, |o| o.lp, &check);
            }
        }
    }
}

/// Each way's own curve, from the textbook's `s`-plane formula with its frequencies bent as the
/// bilinear transform bends them: `1`, `s`, `s²` and `s² + 1` over `s² + k·s + 1`.
#[test]
fn each_way_has_its_own_curve() {
    let (cutoff, points) = (1_000.0, [50.0, 250.0, 700.0, 1_000.0, 1_500.0, 4_000.0, 16_000.0]);
    let bent = |hz: f64| libm::tan(PI * hz / f64::from(RATE));
    for q in [0.5, 2.0, 20.0] {
        for (i, (name, pick)) in WAYS.into_iter().enumerate() {
            let curve: String = points
                .iter()
                // A notch at its centre is nothing, which has no dB.
                .filter(|hz| !(name == "notch" && **hz == cutoff))
                .map(|&hz| {
                    let w = bent(hz) / bent(cutoff);
                    let over = libm::hypot(1.0 - w * w, w / q);
                    let top = [1.0, w, w * w, (1.0 - w * w).abs()][i];
                    format!("[{hz}, {}],", 20.0 * libm::log10(top / over))
                })
                .collect();
            let checks = format!(
                "[[check]]\nmeasure = \"response\"\nexpect = {{ curve = [{curve}], tol = 0.01 }}\n\
                 [[check]]\nmeasure = \"linear\"\nexpect = {{ holds = true }}\n\
                 [[check]]\nmeasure = \"blocks\"\nexpect = {{ holds = true }}\n\
                 [[check]]\nmeasure = \"deterministic\"\nexpect = {{ holds = true }}\n"
            );
            assayed(&format!("{name}, q {q}"), RATE, coef(cutoff, q), pick, &checks);
        }
    }
    // And at the cutoff the notch is nothing, once what it began with has died away.
    let mut y = sine(cutoff, 1.0, RATE as usize, RATE);
    Still::new(coef(cutoff, 0.5), |o| o.notch).process(&mut y);
    let left = y[y.len() / 2..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
    assert!(left < 1e-6, "{left}");
}

/// assay's `synth` pack on each way out, held to the same textbook curve. Then broken on purpose: a cutoff a
/// twentieth out, a gain that steps by the block and a tail that's no number, each failing by its own check.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    use rigs::{Broken, Fault};
    let (cutoff, q) = (1_000.0, 2.0);
    let bent = |hz: f64| libm::tan(PI * hz / f64::from(RATE));
    let plan = |i: usize| {
        let curve: String = [50.0, 250.0, 700.0, 1_500.0, 4_000.0, 16_000.0]
            .iter()
            .map(|&hz| {
                let w = bent(hz) / bent(cutoff);
                let top = [1.0, w, w * w, (1.0 - w * w).abs()][i];
                format!("[{hz}, {}],", 20.0 * libm::log10(top / libm::hypot(1.0 - w * w, w / q)))
            })
            .collect();
        let text = format!(
            "schema = 1\nname = \"{}\"\nrate = {RATE}\npack = \"synth\"\n[stated]\ncurve = [{curve}]\n",
            WAYS[i].0
        );
        Plan::from_toml(&text).unwrap()
    };
    for (i, (_, pick)) in WAYS.into_iter().enumerate() {
        analyze_probe::run(&plan(i), || Still::new(coef(cutoff, q), pick)).must_pass();
    }
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("the broken ones skipped: slow, set FAMILY_SLOW=1 to run them");
        return;
    }
    let low = |hz: f64| Still::new(coef(hz, q), WAYS[0].1);
    let off = analyze_probe::run(&plan(0), || low(cutoff * 1.05));
    assert_eq!(off.not_passed(), ["response"]);
    for (fault, by) in [(Fault::Zipper, "blocks"), (Fault::Quiet, "finite")] {
        let report = analyze_probe::run(&plan(0).only(by), || Broken::new(low(cutoff), fault));
        assert_eq!(report.not_passed(), [by], "{fault:?}");
    }
}

/// Cutoffs swung by a full-scale sine of `hz` over the ten octaves from 20 Hz to 20 kHz.
fn swung(hz: f64) -> impl Fn(usize) -> f64 {
    move |n| {
        let lfo = libm::sin(TAU * hz * n as f64 / f64::from(RATE));
        20.0 * libm::pow(1_000.0, 0.5 + 0.5 * lfo)
    }
}

const SWINGS: [f64; 5] = [0.7, 30.0, 440.0, 5_000.0, 31_000.0];

#[test]
fn the_ways_out_add_up_to_the_input() {
    let x = noise(100_000, 1.0, 7);
    for q in [0.5, FRAC_1_SQRT_2, 5.0, 50.0] {
        for swing in SWINGS {
            let (at, mut svf) = (swung(swing), Svf::new());
            for (n, &x) in x.iter().enumerate() {
                let o = svf.run(&coef(at(n), q), x);
                assert!((o.hp + o.bp / q + o.lp - x).abs() < 1e-12, "q {q}, {swing} Hz, {n}: {o:?}");
                assert!((o.notch - (o.lp + o.hp)).abs() < 1e-12, "q {q}, {swing} Hz, {n}: {o:?}");
            }
        }
    }
}

/// The low and the band stay under `2·q`. The high and the notch can't at a low Q, since a jump from
/// −1 to 1 goes straight through them: they're held to what that leaves, `2·q + 2` and 3.
#[test]
fn a_moving_cutoff_never_runs_away() {
    const N: usize = 100_000;
    let table = [
        (0.5, [1.00, 0.98, 2.56, 2.66]),
        (FRAC_1_SQRT_2, [1.21, 1.15, 2.41, 2.41]),
        (2.0, [2.60, 2.56, 3.73, 2.09]),
        (10.0, [11.6, 11.6, 12.5, 1.91]),
        (50.0, [27.5, 27.5, 28.0, 1.54]),
    ];
    let square = |hz| sine(hz, 1.0, N, RATE).iter().map(|v| 1f64.copysign(*v)).collect::<Vec<_>>();
    for (q, was) in table {
        let mut most = [0.0f64; 4];
        for swing in SWINGS {
            let at = swung(swing);
            let coefs: Vec<Coef> = (0..N).map(|n| coef(at(n), q)).collect();
            let sines = [sine(997.0, 1.0, N, RATE), sine(swing, 1.0, N, RATE)];
            for x in sines.into_iter().chain([noise(N, 1.0, 3), square(997.0), square(swing)]) {
                let mut svf = Svf::new();
                for (c, &x) in coefs.iter().zip(&x) {
                    let o = svf.run(c, x);
                    for (m, (name, pick)) in most.iter_mut().zip(WAYS) {
                        assert!(pick(o).is_finite(), "{name}, q {q}, {swing} Hz");
                        *m = m.max(pick(o).abs());
                    }
                }
            }
        }
        eprintln!("q {q:.3}: {most:.3?}");
        for (i, ceiling) in [2.0 * q, 2.0 * q, 2.0 * q + 2.0, 3.0].into_iter().enumerate() {
            let (name, m) = (WAYS[i].0, most[i]);
            assert!(m <= ceiling, "{name}, q {q}: {m} over {ceiling}");
            assert!((m / was[i] - 1.0).abs() < 0.01, "{name}, q {q}: {m}, the header has {}", was[i]);
        }
    }
}

/// With nothing coming in, what it holds never grows, wherever the cutoff goes.
#[test]
fn what_it_holds_only_dies_away() {
    let jumps = noise(100_000, 1.0, 11);
    let mut svf = Svf { s: [1.0, -1.0] };
    let mut held = libm::hypot(svf.s[0], svf.s[1]);
    for j in jumps {
        svf.run(&coef(20.0 * libm::pow(1_000.0, 0.5 + 0.5 * j), 50.0), 0.0);
        let now = libm::hypot(svf.s[0], svf.s[1]);
        assert!(now <= held * (1.0 + 1e-15), "{now} {held}");
        held = now;
    }
    assert!(held < 1e-3, "{held}");
}

#[test]
fn silence_in_is_silence_out() {
    let mut svf = Svf::new();
    for n in 0..10_000 {
        let o = svf.run(&coef(swung(30.0)(n), 50.0), 0.0);
        assert_eq!(o, Out { lp: 0.0, bp: 0.0, hp: 0.0, notch: 0.0 });
    }
    // And after a sound it falls to nothing, not to numbers too small to hear.
    let mut unit = Still::new(coef(1_000.0, 0.7), |o| o.lp);
    rigs::tail(&mut unit, &noise(RATE as usize, 1.0, 5), RATE);
    assert_eq!(unit.mem[0], Svf::new());
}

#[test]
fn the_same_on_a_fresh_run_and_after_a_reset() {
    let x = noise(100_000, 1.0, 9);
    let at = swung(440.0);
    let mut svf = Svf::new();
    let mut run = || -> Vec<Out> {
        svf.reset();
        x.iter().enumerate().map(|(n, &x)| svf.run(&coef(at(n), 8.0), x)).collect()
    };
    let first = run();
    assert!(first == run());
}

/// What it costs, printed and never judged: `cargo test -p dsp-svf cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: u32 = 200_000;
    let time = |name: &str, f: &mut dyn FnMut(u32) -> f64| {
        let t = std::time::Instant::now();
        let mut sum = 0.0;
        for i in 0..N {
            sum += f(std::hint::black_box(i));
        }
        std::hint::black_box(sum);
        eprintln!("{name}: {:.1} ns a sample", t.elapsed().as_nanos() as f64 / f64::from(N));
    };
    let x = |i: u32| f64::from(i % 100) / 100.0;
    let all = |o: Out| o.lp + o.bp + o.hp + o.notch;
    let (mut svf, still) = (Svf::new(), coef(1_000.0, 2.0));
    time("its cutoff still", &mut |i| all(svf.run(&still, x(i))));
    let mut svf = Svf::new();
    time("its cutoff moving", &mut |i| all(svf.run(&coef(1_000.0 + f64::from(i % 1_000), 2.0), x(i))));
}

/// The slowest pole's size is how fast it falls once it's left alone, two together or two apart.
#[test]
fn it_rings_by_its_slowest_pole() {
    for q in [0.1, 0.4, 0.707, 2.0, 20.0] {
        for hz in [50.0, 1_000.0, 25_000.0] {
            let c = coef(hz, q);
            let mut svf = Svf::new();
            svf.run(&c, 1.0);
            // How much is held, whichever of the two it's in, over a stretch where only the slowest is left.
            let mut held = |n: usize| {
                (0..n).for_each(|_| {
                    svf.run(&c, 0.0);
                });
                svf.s[0].hypot(svf.s[1])
            };
            let n = dsp_control::ring(c.pole(), -600.0);
            let (a, b) = (held(n), held(n));
            let fell = 20.0 * (b / a).log10();
            assert!((-620.0..-580.0).contains(&fell), "Q {q} at {hz}: fell {fell} dB, not 600");
        }
    }
}
