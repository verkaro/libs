//! Step S9's checks (`BRIEF-lunchbox-libs.md`).

use super::*;
use analyze_probe::Plan;
use analyze_testkit::db;
use analyze_testkit::measure::{peak, tone};
use analyze_testkit::rigs::Unit as Rig;
use analyze_testkit::signal::{noise, sine};
use core_rng::{between, draw};
use synth_osc::fast::exp2;

const RATE: u32 = 96_000;
const R: f64 = RATE as f64;
const MODES: [Mode; 3] = [Mode::LowPass, Mode::Vca, Mode::Both];

/// Samples in so many seconds at `rate`.
fn samples(secs: f64, rate: f64) -> usize {
    (secs * rate).round() as usize
}

/// A light on for the first `on` samples of `n`.
fn ping(on: usize, n: usize) -> impl Iterator<Item = f64> {
    (0..n).map(move |k| if k < on { 1.0 } else { 0.0 })
}

fn through(x: &[f64], light: impl Iterator<Item = f64>, mode: Mode) -> Vec<f64> {
    let mut g = Lpg::new(R);
    x.iter().zip(light).map(|(x, cv)| g.run(*x, cv, mode)).collect()
}

/// How long after sample `on` it's last over a thousandth of its loudest since, ms.
fn fade(y: &[f64], on: usize) -> f64 {
    let y = &y[on - 1..];
    let top = peak(y);
    1000.0 * y.iter().rposition(|v| v.abs() > top * 1e-3).unwrap() as f64 / R
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    let default = |id| dsp_control::find(controls(), id).unwrap().default;
    let g = Lpg::new(R);
    assert_eq!([default("off.short"), default("off.long")], [g.cell.short, g.cell.long]);
    assert_eq!(default("response"), g.response);
    assert_eq!(MODES[default("mode") as usize], Mode::default());
}

/// To 90 parts in 100 in 5 ms, at any rate; and from full to a thousandth in the time off, to the sample,
/// where the two times are one and how long it was lit doesn't come into it.
#[test]
fn it_comes_up_in_5_ms_and_fades_in_its_time() {
    for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        let mut v = Vactrol::new(rate);
        let up = 1 + (0..).position(|_| v.next(1.0) >= 0.9 - 1e-12).unwrap();
        assert!((up as f64 - 0.005 * rate).abs() <= 1.0, "{up} samples at {rate}");
        for octaves in [-5.0, -2.0, 1.0] {
            let mut v = Vactrol::new(rate);
            (v.short, v.long) = (octaves, octaves);
            (0..samples(0.1, rate)).for_each(|_| {
                v.next(1.0);
            });
            assert_eq!(v.level(), 1.0);
            let down = 1 + (0..).position(|_| v.next(0.0) <= 1e-3).unwrap();
            let want = exp2(octaves) * rate;
            assert!((down as f64 - want).abs() <= 1.0, "{down} samples at {rate}, not {want}");
        }
    }
}

/// Never faster than its two times allow, nor past its light, and slower the longer it was lit.
#[test]
fn it_fades_slower_the_longer_it_was_lit() {
    let mut last = 0.0;
    for lit in [0.005, 0.02, 0.1, 0.3, 1.0, 5.0] {
        let on = samples(lit, R);
        let mut v = Vactrol::new(R);
        let y: Vec<f64> = ping(on, on + RATE as usize).map(|cv| v.next(cv)).collect();
        let ms = fade(&y, on);
        println!("lit {lit} s: 60 dB down in {ms:.0} ms");
        assert!(ms > last && ms > 250.0 && ms < 500.0, "{lit}: {ms} ms, after {last}");
        assert!(y[on..].windows(2).all(|w| w[1] <= w[0]));
        last = ms;
    }
    // Pings close together lengthen each other.
    let mut v = Vactrol::new(R);
    let every = samples(0.125, R);
    let y: Vec<f64> = (0..8 * every).map(|k| v.next(if k % every < 480 { 1.0 } else { 0.0 })).collect();
    let ends: Vec<f64> = y.chunks(every).map(|c| c[every - 1]).collect();
    println!("left at each of eight pings' ends: {ends:.4?}");
    assert!(ends.windows(2).all(|w| w[1] > w[0]));
}

/// The level never jumps: up by no more than its 5 ms allow, down by no more than its fastest fade.
#[test]
fn the_level_never_jumps() {
    let (mut v, mut last) = (Vactrol::new(R), 0.0);
    let (mut up, mut down) = (0.0f64, 0.0f64);
    for k in 0..1_000_000u64 {
        // Held for 1 to 2,000 samples, or thrown about every one.
        let hold = if k % 100_000 < 50_000 { 1 + 1_999 * (k / 100_000 % 2) } else { 1 };
        let y = v.next(between(-0.5, 1.5, draw(4, 0, k / hold, 0)));
        assert!((0.0..=1.0).contains(&y), "{k}: {y}");
        (up, down) = (up.max(y - last), down.max(last - y));
        last = y;
    }
    println!("the most it moved in a sample: {up:.5} up, {down:.6} down");
    // 1 less in a 480th root of a tenth; and 4 × 5.52 time constants in 250 ms.
    assert!(up <= 1.0 - libm::pow(0.1, 1.0 / 480.0) + 1e-12 && up > 0.004, "{up}");
    assert!(down <= 4.0 * 5.5245 / (0.25 * R) && down > 0.0, "{down}");
}

#[test]
fn held_open_a_vca_is_the_input() {
    let n = RATE as usize / 5;
    for hz in [100.0, 1_000.0, 10_000.0] {
        let x = sine(hz, 1.0, 2 * n, RATE);
        for (mode, most) in [(Mode::Vca, 1e-9), (Mode::LowPass, 0.3), (Mode::Both, 0.3)] {
            let y = through(&x, std::iter::repeat(1.0), mode);
            let off = db(tone(&y, hz, RATE, n, n).0);
            println!("{mode:?} at {hz} Hz, held open: {off:.4} dB");
            assert!(off.abs() < most, "{mode:?} {hz}: {off}");
            if mode == Mode::Vca {
                assert_eq!(y[n..], x[n..]);
            }
        }
    }
}

/// The low-pass turns where the level says, 3 dB down.
#[test]
fn the_cutoff_goes_as_the_level() {
    let n = RATE as usize;
    for cv in [0.01, 0.05, 0.5] {
        let hz = (SHUT_HZ + (OPEN_HZ - SHUT_HZ) * cv).round();
        let y = through(&sine(hz, 1.0, 2 * n, RATE), std::iter::repeat(cv), Mode::LowPass);
        let down = db(tone(&y, hz, RATE, n, n).0);
        println!("held at {cv}: {down:.3} dB at {hz} Hz");
        assert!((down + 3.01).abs() < 0.02, "{cv}: {down}");
    }
}

/// Dark is silence, to the bit: before it was ever lit, and once a ping has died away.
#[test]
fn at_rest_its_silent() {
    let on = samples(0.5, R);
    for x in [
        sine(50.0, 1.0, 4 * RATE as usize, RATE),
        noise(4 * RATE as usize, 1.0, 1),
        vec![1.0; 4 * RATE as usize],
    ] {
        for mode in MODES {
            assert!(through(&x, std::iter::repeat(0.0), mode).iter().all(|v| *v == 0.0), "{mode:?}");
            let y = through(&x, ping(on, x.len()), mode);
            let last = y.iter().rposition(|v| *v != 0.0).unwrap();
            let secs = (last - on) as f64 / R;
            println!("{mode:?}: nothing at all after {secs:.2} s");
            assert!(secs < 1.5, "{mode:?}: {secs}");
        }
    }
}

/// The brief's: a 1 ms ping falls 60 dB in 100 ms to 1 s, in every mode; and the header's two tables.
#[test]
fn a_ping_dies_away_as_the_header_says() {
    let mut v = Vactrol::new(R);
    let y: Vec<f64> = ping(96, 40_000).map(|cv| v.next(cv)).collect();
    let at = [0.0, 10.0, 25.0, 50.0, 100.0, 150.0, 200.0, 300.0];
    let levels = at.map(|ms: f64| db(y[95 + (ms * 96.0) as usize]));
    println!("//! | the cell, dB | {} |", levels.map(|v| format!("{v:.1}")).join(" | "));
    for (got, was) in levels.into_iter().zip(LEVELS) {
        assert!((got - was).abs() < 0.1, "{got}, the header has {was}");
    }
    for (name, lit, was) in TIMES {
        let on = samples(lit, R);
        let n = on + samples(1.0, R);
        let mut v = Vactrol::new(R);
        let cell: Vec<f64> = ping(on, n).map(|cv| v.next(cv)).collect();
        let mut got = vec![fade(&cell, on)];
        for hz in [200.0, 1_000.0] {
            let x = sine(hz, 1.0, n, RATE);
            got.extend(MODES.map(|m| fade(&through(&x, ping(on, n), m), on)));
        }
        let row: Vec<String> = got.iter().map(|v| format!("{v:.0}")).collect();
        println!("//! | {name} | {} |", row.join(" | "));
        for (got, was) in got.into_iter().zip(was) {
            assert!((100.0..1_000.0).contains(&got), "lit {name}: {got} ms");
            assert!((got - was).abs() < 1.0, "lit {name}: {got} ms, the header has {was}");
        }
    }
}

const LEVELS: [f64; 8] = [-8.7, -12.3, -16.8, -23.0, -33.7, -43.6, -53.3, -72.4];
const TIMES: [(&str, f64, [f64; 7]); 4] = [
    ("1 ms", 0.001, [280.0, 345.0, 175.0, 152.0, 246.0, 176.0, 112.0]),
    ("5 ms", 0.005, [259.0, 366.0, 157.0, 150.0, 265.0, 155.0, 112.0]),
    ("100 ms", 0.1, [340.0, 486.0, 206.0, 198.0, 355.0, 203.0, 149.0]),
    ("1 s", 1.0, [471.0, 664.0, 286.0, 275.0, 490.0, 284.0, 210.0]),
];

/// A light and settings thrown about at any speed, and what isn't a number: it goes on, no louder than the
/// low-pass can make it.
#[test]
fn whatever_comes_in_it_goes_on() {
    for mode in MODES {
        let mut g = Lpg::new(R);
        let mut top = 0.0f64;
        for (k, x) in noise(300_000, 1.0, 6).into_iter().enumerate() {
            let of = |what, lo, hi| between(lo, hi, draw(8, 0, k as u64, what));
            let bad = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY][k % 3];
            let odd = k % 7 == 0;
            (g.cell.short, g.cell.long) = (of(0, -12.0, 5.0), if odd { bad } else { of(1, -12.0, 5.0) });
            g.response = of(2, 0.5, 4.0);
            let y = g.run(if odd { bad } else { x }, if k % 5 == 0 { bad } else { of(3, -1.0, 2.0) }, mode);
            assert!(y.is_finite(), "{mode:?} {k}");
            top = top.max(y.abs());
        }
        println!("{mode:?}: {top:.3} at the most");
        assert!(top < 1.3, "{mode:?}: {top}");
        // And it shuts, whatever it's been through.
        (g.cell.short, g.cell.long) = (vactrol::SHORT, vactrol::LONG);
        (0..RATE).for_each(|_| {
            g.run(1.0, 0.0, mode);
        });
        assert_eq!(g.run(1.0, 0.0, mode), 0.0);
    }
}

/// For assay's engine: pinged by itself, five times a second.
struct Pinged([Lpg; 2], [u32; 2], Mode);

impl Pinged {
    fn through(&mut self, i: usize, x: &mut [f64]) {
        for v in x {
            let cv = if self.1[i] % 19_200 < 480 { 1.0 } else { 0.0 };
            self.1[i] += 1;
            *v = self.0[i].run(*v, cv, self.2);
        }
    }
}

impl Rig for Pinged {
    fn process(&mut self, x: &mut [f64]) {
        self.through(0, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.through(0, l);
        self.through(1, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

#[test]
fn assays_engine_says_a_trigger_gives_the_same_bits() {
    for mode in MODES {
        let text = format!(
            "schema = 1\nname = \"a low-pass gate\"\nrate = {RATE}\nceiling_dbfs = 0\n\
             [[check]]\nmeasure = \"blocks\"\nexpect = {{ holds = true }}\n\
             [[check]]\nmeasure = \"deterministic\"\nexpect = {{ holds = true }}\n"
        );
        let make = || Pinged([Lpg::new(R); 2], [0; 2], mode);
        analyze_probe::run(&Plan::from_toml(&text).unwrap(), make).must_pass();
    }
}

/// For assay's engine: its light held.
struct Lit([Lpg; 2], f64, Mode);

impl Rig for Lit {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = self.0[0].run(*v, self.1, self.2));
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (g, x) in self.0.iter_mut().zip([l, r]) {
            x.iter_mut().for_each(|v| *v = g.run(*v, self.1, self.2));
        }
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// assay's `synth` pack on each mode with the light held at full, a quarter and a twentieth, against the design's
/// arithmetic: a two-pole low-pass, flat to its cutoff, from 20 Hz to 20 kHz as the level goes, and a gain of
/// the level to the power 1.5. Then broken on purpose: the light a tenth out, a gain that steps by the block
/// and a tail that's no number. How long it takes to shut is the other tests'.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    use analyze_testkit::rigs::{Broken, Fault};
    let plan = |mode: Mode, level: f64| {
        let bent = |hz: f64| libm::tan(std::f64::consts::PI * hz / R);
        let curve: String = [50.0, 200.0, 1_000.0, 4_000.0, 15_000.0]
            .iter()
            .map(|&hz| {
                let w = bent(hz) / bent(20.0 + 19_980.0 * level);
                let low = 1.0 / libm::sqrt(1.0 + w.powi(4));
                let gain = libm::pow(level, 1.5);
                let out = match mode {
                    Mode::LowPass => low,
                    Mode::Vca => gain,
                    Mode::Both => low * gain,
                };
                format!("[{hz}, {}],", db(out))
            })
            .collect();
        let text = format!(
            "schema = 1\nname = \"{mode:?}, lit {level}\"\nrate = {RATE}\npack = \"synth\"\n\
             [stated]\ncurve = [{curve}]\n"
        );
        Plan::from_toml(&text).unwrap()
    };
    let lit = |mode: Mode, level: f64| Lit([Lpg::new(R); 2], level, mode);
    for mode in MODES {
        for level in [1.0, 0.25, 0.05] {
            analyze_probe::run(&plan(mode, level), || lit(mode, level)).must_pass();
        }
    }
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("the broken ones skipped: slow, set FAMILY_SLOW=1 to run them");
        return;
    }
    let both = plan(Mode::Both, 0.25);
    let off = analyze_probe::run(&both, || lit(Mode::Both, 0.275));
    assert_eq!(off.not_passed(), ["response"]);
    for (fault, by) in [(Fault::Zipper, "blocks"), (Fault::Quiet, "finite")] {
        let report = analyze_probe::run(&both.only(by), || Broken::new(lit(Mode::Both, 0.25), fault));
        assert_eq!(report.not_passed(), [by], "{fault:?}");
    }
}

/// What it costs, printed and never judged: `cargo test -p synth-lpg cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: u32 = 200_000;
    let x = sine(200.0, 1.0, N as usize, RATE);
    for (name, every, lit) in [("dark", N, 0), ("held", N, N), ("pinged", 19_200, 480)] {
        let mut g = Lpg::new(R);
        let t = std::time::Instant::now();
        let sum: f64 = (0..N)
            .zip(&x)
            .map(|(k, x)| {
                g.run(std::hint::black_box(*x), if k % every < lit { 1.0 } else { 0.0 }, Mode::Both)
            })
            .sum();
        std::hint::black_box(sum);
        println!("{name}: {:.1} ns a sample", t.elapsed().as_nanos() as f64 / f64::from(N));
    }
}
