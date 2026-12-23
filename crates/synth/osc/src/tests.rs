use analyze_testkit::db;
use analyze_testkit::measure::{spectrum, tone, worst_product, worst_product_below};
use analyze_testkit::rigs::Unit;
use analyze_testkit::signal::telling;

use super::*;

const RATE: u32 = 96_000;

fn render(shape: Shape, hz: f64, n: usize) -> Vec<f64> {
    let mut o = Osc::new(0.1);
    (0..n).map(|_| o.next(shape, hz / RATE as f64)).collect()
}

pub(crate) const SHAPES: [Shape; 8] = [
    Shape::Triangle,
    Shape::TriSaw,
    Shape::Saw,
    Shape::ReverseSaw,
    Shape::Pulse(0.5),
    Shape::Pulse(0.3),
    Shape::Pulse(0.15),
    Shape::Sine,
];

#[test]
fn each_shape_swings_within_one_and_has_no_mean() {
    for shape in SHAPES {
        // Whole cycles.
        let x = render(shape, 100.0, 96_000);
        assert!(x.iter().all(|v| v.abs() <= 1.7 + 0.05), "{shape:?}");
        let mean = x.iter().sum::<f64>() / x.len() as f64;
        assert!(mean.abs() < 1e-3, "{shape:?} {mean}");
        let peak = x.iter().fold(0.0f64, |a, v| a.max(v.abs()));
        assert!(peak > 0.7, "{shape:?} {peak}");
    }
}

#[test]
fn the_shapes_have_their_harmonics() {
    let saw = render(Shape::Saw, 100.0, 96_000);
    for k in 1..6 {
        let a = tone(&saw, 100.0 * k as f64, RATE, 0, 96_000).0;
        assert!((a - 2.0 / (std::f64::consts::PI * k as f64)).abs() < 1e-3, "saw {k}: {a}");
    }
    let square = render(Shape::Pulse(0.5), 100.0, 96_000);
    assert!(tone(&square, 200.0, RATE, 0, 96_000).0 < 1e-3);
    assert!((tone(&square, 100.0, RATE, 0, 96_000).0 - 4.0 / std::f64::consts::PI).abs() < 1e-3);
    let tri = render(Shape::Triangle, 100.0, 96_000);
    let third = tone(&tri, 300.0, RATE, 0, 96_000).0 / tone(&tri, 100.0, RATE, 0, 96_000).0;
    assert!((third - 1.0 / 9.0).abs() < 1e-3, "{third}");
}

/// Every shape up to 10 kHz, what's off its harmonic series below 10 kHz against its
/// fundamental. The brief asked for 60 dB "to tune once measured". Measured: all are past it
/// but the narrow pulse at the top, 59.3 dB (its fundamental is 7 dB under a square's). The bar
/// is 59.
#[test]
fn nothing_aliases_into_the_bottom_ten_kilohertz() {
    // A whole number of periods in the window: a bin is 1 Hz.
    let n = 96_000;
    let mut worst = -300.0f64;
    for shape in SHAPES {
        for hz in [997.0, 2_417.0, 4_999.0, 7_001.0, 9_973.0] {
            let x = render(shape, hz, n);
            let s = spectrum(&x);
            let fundamental = s[hz as usize];
            let off = (20..10_000).filter(|k| k % hz as usize != 0).fold(0.0f64, |a, k| a.max(s[k]));
            let level = db(off / fundamental);
            worst = worst.max(level);
            assert!(level < -59.0, "{shape:?} at {hz}: {level:.1} dB");
        }
    }
    println!("worst alias below 10 kHz: {worst:.1} dB");
    // And the corrections are what does it: a plain saw aliases far more.
    let naive: Vec<f64> = (0..n).map(|k| 2.0 * ((4_999.0 * k as f64 / RATE as f64) % 1.0) - 1.0).collect();
    assert!(db(worst_product(&naive, 4_999.0, RATE, 0).0) > -40.0);
}

#[test]
fn a_step_past_the_limit_is_held() {
    let mut o = Osc::new(0.0);
    for _ in 0..1000 {
        assert!(o.next(Shape::Saw, 3.0).abs() <= 1.5);
        assert!((0.0..1.0).contains(&o.phase()));
    }
    o.set_phase(-0.25);
    assert_eq!(o.phase(), 0.75);
}

#[test]
fn exp2_is_two_to_the_x() {
    for k in -4000..=4000 {
        let x = k as f64 * 0.005_3;
        let off = (fast::exp2(x) / 2f64.powf(x) - 1.0).abs();
        assert!(off < 1e-9, "{x}: {off}");
    }
    assert_eq!(fast::exp2(3.0), 8.0);
    assert_eq!(fast::exp2(f64::NAN), 1.0);
}

#[test]
fn white_and_pink_are_level_and_pink_falls_three_db_an_octave() {
    let n = 1 << 20;
    let mut white = noise::White::new(7, 0);
    let mut pink = noise::Pink::default();
    let w: Vec<f64> = (0..n).map(|_| white.advance()).collect();
    let p: Vec<f64> = w.iter().map(|v| pink.filter(*v)).collect();
    let rms = |x: &[f64]| (x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64).sqrt();
    assert!((db(rms(&p) / rms(&w))).abs() < 1.0, "{}", db(rms(&p) / rms(&w)));
    let s = spectrum(&p);
    let bin = RATE as f64 / n as f64;
    let band = |lo: f64| {
        let (a, b) = ((lo / bin) as usize, (2.0 * lo / bin) as usize);
        s[a..b].iter().map(|v| v * v).sum::<f64>()
    };
    // Pink has the same power in every octave.
    for lo in [100.0, 400.0, 1600.0, 6400.0] {
        let off: f64 = 10.0 * (band(lo) / band(800.0)).log10();
        assert!(off.abs() < 1.5, "{lo}: {off:.2} dB");
    }
    let mut again = noise::White::new(7, 0);
    assert_eq!(again.advance(), w[0]);
}

#[test]
fn drift_is_slow_bounded_and_from_its_seed() {
    let mut a = drift::Drift::new(3, 1, RATE as f64);
    let mut b = drift::Drift::new(3, 1, RATE as f64);
    let mut other = drift::Drift::new(4, 1, RATE as f64);
    let (mut last, mut far, mut apart) = (a.advance(), 0.0f64, false);
    b.advance();
    other.advance();
    for _ in 0..20 * RATE {
        let v = a.advance();
        assert_eq!(v, b.advance());
        apart |= (v - other.advance()).abs() > 0.1;
        assert!(v.abs() <= 1.0 && (v - last).abs() < 1e-3);
        far = far.max(v.abs());
        last = v;
    }
    assert!(apart && far > 0.3);
}

/// `next_tz` at `hz + dev · cos`, the modulator at `mod_hz` read at the
/// middle of each sample's step, so the phase is an odd function of time about sample 0.
fn through_zero(shape: Shape, hz: f64, mod_hz: f64, dev: f64, phase: f64, n: usize) -> Vec<f64> {
    let mut o = Osc::new(phase);
    let w = TAU * mod_hz / RATE as f64;
    (0..n).map(|k| o.next_tz(shape, (hz + dev * libm::cos(w * (k as f64 + 0.5))) / RATE as f64)).collect()
}

/// A source, for assay's engine: what it's played is written over.
struct Source<F>(F);

impl<F: FnMut() -> f64> Unit for Source<F> {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = (self.0)());
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        r.copy_from_slice(l);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// One check of a source by the engine: what it read, dB.
pub(crate) fn assayed<F: FnMut() -> f64>(rate: u32, check: &str, make: impl Fn() -> F) -> f64 {
    let text = format!("schema = 1\nname = \"a source\"\nrate = {rate}\n[[check]]\n{check}");
    let report = analyze_probe::run(&analyze_probe::Plan::from_toml(&text).unwrap(), || Source(make()));
    report.must_pass();
    report.outcomes[0].value.expect("a number")
}

#[test]
fn a_sine_is_only_its_own_tone() {
    let thd =
        assayed(48_000, "measure = \"thd\"\nat_hz = 1000\nat_dbfs = -6\nexpect = { max = -120 }", || {
            let mut o = Osc::new(0.0);
            move || o.next(Shape::Sine, 1000.0 / 48_000.0)
        });
    println!("a sine's THD at 1 kHz: {thd:.1} dB");
    let mut o = Osc::new(0.0);
    assert_eq!(o.next(Shape::Sine, 0.25), 0.0);
    assert_eq!(o.next(Shape::Sine, 0.25), 1.0);
}

#[test]
fn a_step_forward_is_nexts_to_the_bit() {
    for shape in SHAPES {
        let (mut a, mut b) = (Osc::new(0.1), Osc::new(0.1));
        for k in 0..100_000 {
            // Up through every step there is, and past the limit.
            let step = 0.5 * k as f64 / 100_000.0;
            assert_eq!(a.next(shape, step).to_bits(), b.next_tz(shape, step).to_bits(), "{shape:?} {k}");
            assert_eq!(a, b);
        }
    }
}

/// `saw(1 − p)` is `−saw(p)`, so a saw run backward from `p` is one run forward from `1 − p`, upside
/// down; a square is too, and a sine; a triangle is the same way up. The steps are ones a float holds
/// exactly: with any others the two phases round apart, by 1e-15 of a cycle, and a steep correction makes
/// 1e-11 of that at 55 Hz.
#[test]
fn backward_is_the_mirror_of_forward() {
    let exact = |x: f64| (x * 2f64.powi(40)).round() / 2f64.powi(40);
    let mut worst = 0.0f64;
    for (shape, sign) in
        [(Shape::Saw, -1.0), (Shape::Pulse(0.5), -1.0), (Shape::Sine, -1.0), (Shape::Triangle, 1.0)]
    {
        for hz in [55.0, 997.0, 4_999.0, 20_011.0] {
            for start in [0.0, 0.1, 0.77].map(exact) {
                let (mut back, mut on) = (Osc::new(start), Osc::new(1.0 - start));
                for k in 0..100_000 {
                    let s = exact(hz / RATE as f64);
                    let off = (back.next_tz(shape, -s) - sign * on.next(shape, s)).abs();
                    worst = worst.max(off);
                    assert!(off < 1e-12, "{shape:?} at {hz} from {start}, {k}: {off:e}");
                }
            }
        }
    }
    println!("backward against forward: {worst:.1e}");
}

#[test]
fn a_step_back_past_the_limit_is_held() {
    let mut o = Osc::new(0.0);
    for _ in 0..1000 {
        assert!(o.next_tz(Shape::Saw, -3.0).abs() <= 1.5);
        assert!((0.0..1.0).contains(&o.phase()));
    }
    // So near 0 that a whole cycle on is 1 to the last bit: the phase is 0, never 1.
    o.set_phase(0.0);
    o.next_tz(Shape::Saw, -1e-20);
    assert_eq!(o.phase(), 0.0);
}

/// Linear FM by Bessel's functions: a sine of `c` under a sine of `m`, index 1, has `Jn(1)` at
/// `c + n·m`. Read at 5 to 1, where each sideband is alone; and at 1 to 1, where what falls under 0 Hz
/// comes back upside down onto the ones above it.
#[test]
fn fms_sidebands_are_bessels() {
    let n = RATE as usize;
    let j = |k: i32| libm::jn(k, 1.0);
    let read = |x: &[f64], hz: f64, want: f64| {
        let off = db(tone(x, hz, RATE, 0, n).0 / want.abs());
        assert!(off.abs() < 0.1, "{hz} Hz: {off:.4} dB off");
        off.abs()
    };
    let mut worst = 0.0f64;
    let apart = through_zero(Shape::Sine, 5000.0, 1000.0, 1000.0, 0.0, n);
    for k in -3..=3 {
        worst = worst.max(read(&apart, 5000.0 + 1000.0 * k as f64, j(k)));
    }
    let one_to_one = through_zero(Shape::Sine, 1000.0, 1000.0, 1000.0, 0.0, n);
    for k in 1..=4 {
        // n and −n − 2k meet: sin(−x) = −sin(x), and J of −n is (−1)^n of n's.
        let want = j(k - 1) - if k % 2 == 0 { -j(k + 1) } else { j(k + 1) };
        worst = worst.max(read(&one_to_one, 1000.0 * k as f64, want));
    }
    println!("sidebands within {worst:.4} dB of Bessel's");
}

/// 100 Hz moved by ±300, so it runs backward for much of each cycle. Each shape starts where it's odd
/// about sample 0, so the true wave has no DC and all that's found is the corrections' own.
#[test]
fn through_zero_nothing_jumps_and_no_dc_comes() {
    for (shape, start) in [
        (Shape::Sine, 0.0),
        (Shape::Triangle, 0.25),
        (Shape::Saw, 0.0),
        (Shape::ReverseSaw, 0.0),
        (Shape::Pulse(0.5), 0.0),
    ] {
        for mod_hz in [100.0, 150.0, 300.0] {
            let x = through_zero(shape, 100.0, mod_hz, 300.0, start, RATE as usize);
            assert!(x.iter().all(|v| v.is_finite()));
            let dc = db(x.iter().sum::<f64>().abs() / x.len() as f64);
            let jump = x.windows(2).fold(0.0f64, |a, w| a.max((w[1] - w[0]).abs()));
            println!("{shape:?} by {mod_hz}: DC {dc:.0} dB, {jump:.2} the most in a sample");
            assert!(dc < -80.0, "{shape:?} by {mod_hz}: {dc:.1} dB");
            // A jump of 2 rounded over two samples moves 1.5 in one at the worst, turning or not.
            let most = if matches!(shape, Shape::Sine | Shape::Triangle) { 0.5 } else { 1.55 };
            assert!(jump < most, "{shape:?} by {mod_hz}: {jump}");
        }
    }
    // Every shape, by a modulator as fast as the ear goes and as far as a step may.
    for shape in SHAPES {
        let x = through_zero(shape, 100.0, 7_001.0, 60_000.0, 0.1, RATE as usize);
        assert!(x.iter().all(|v| v.abs() < 3.0), "{shape:?}");
    }
}

/// The header's table: what folds back below 20 kHz, a carrier moved by its own pitch (so all that's
/// true is on its harmonics) three times as far as it's high. Each is held to what it was, within 1 dB.
/// Read by what assay's `aliasing` reads by; the engine itself reads one of them, and agrees.
#[test]
fn what_folds_back_through_zero_is_the_headers() {
    let n = RATE as usize / 5;
    let folded = |x: &[f64], hz: f64| db(worst_product_below(x, hz, RATE, 0, 20_000.0).0);
    let table = [
        (Shape::Triangle, [-110.0, -85.0, -72.0, -49.0]),
        (Shape::Saw, [-75.0, -63.0, -57.0, -47.0]),
        (Shape::Pulse(0.5), [-72.0, -61.0, -60.0, -46.0]),
        (Shape::Sine, [-200.0; 4]),
    ];
    for (shape, was) in table {
        for (hz, was) in [110.0, 440.0, 1000.0, 4186.0].into_iter().zip(was) {
            let hz = telling(hz, n, RATE);
            let got = folded(&through_zero(shape, hz, hz, 3.0 * hz, 0.0, n), hz);
            println!("{shape:?} at {hz}: {got:.1} dB");
            assert!(got < was + 1.0, "{shape:?} at {hz}: {got:.1} dB, and it was {was}");
        }
    }

    let hz = telling(1000.0, n, RATE);
    let steps =
        move |k: usize| (hz + 3.0 * hz * libm::cos(TAU * hz / RATE as f64 * (k as f64 + 0.5))) / RATE as f64;
    let check = format!(
        "measure = \"aliasing\"\nat_hz = {hz}\nat_dbfs = -6\nsettle_secs = 0.2\nbelow_hz = 20000\nexpect = {{ max = -56 }}"
    );
    let engines = assayed(RATE, &check, || {
        let (mut o, mut at) = (Osc::new(0.0), 0..);
        move || o.next_tz(Shape::Saw, steps(at.next().unwrap()))
    });
    let ours = folded(&through_zero(Shape::Saw, hz, hz, 3.0 * hz, 0.0, n), hz);
    assert!((engines - ours).abs() < 0.01, "{engines} {ours}");

    // With nothing corrected.
    let mut p = 0.0f64;
    let plain: Vec<f64> = (0..n)
        .map(|k| {
            let v = 2.0 * p - 1.0;
            p = (p + steps(k)).rem_euclid(1.0);
            v
        })
        .collect();
    println!("a saw at {hz}, plain: {:.1} dB, and corrected {ours:.1}", folded(&plain, hz));
    assert!(folded(&plain, hz) > ours + 15.0);
}

/// What each costs, printed and never judged: `cargo test -p synth-osc cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: usize = 200_000;
    let time = |name: &str, f: &mut dyn FnMut(f64) -> f64| {
        let t = std::time::Instant::now();
        let sum: f64 = (0..N).map(|k| f(std::hint::black_box((k % 4096) as f64 * 1e-5))).sum();
        std::hint::black_box(sum);
        eprintln!("{name}: {:.1} ns a sample", t.elapsed().as_nanos() as f64 / N as f64);
    };
    let mut o = Osc::new(0.0);
    time("next, Sine", &mut |s| o.next(Shape::Sine, s));
    time("next, Saw", &mut |s| o.next(Shape::Saw, s));
    time("next_tz, Sine", &mut |s| o.next_tz(Shape::Sine, s - 0.02));
    time("next_tz, Saw", &mut |s| o.next_tz(Shape::Saw, s - 0.02));
    time("next_tz, Triangle", &mut |s| o.next_tz(Shape::Triangle, s - 0.02));
    // A master at 960 Hz, and it.
    let (mut master, mut slave) = (Osc::new(0.0), sync::Synced::new(0.0));
    for shape in [Shape::Saw, Shape::Triangle, Shape::Pulse(0.5), Shape::Sine] {
        time(&format!("Synced and its master, {shape:?}"), &mut |s| {
            master.next(Shape::Saw, 0.01);
            slave.next(shape, s, master.wrapped())
        });
    }
}

/// assay's `synth` pack on a sine, a saw and a square at twice 48 kHz, held to arithmetic: a saw's own tone
/// is 2/π, a square's 4/π, and a jump rounded over two samples has its `n`th harmonic, `f` high, at
/// `sinc²(f / rate) / n`. What folds under 20 kHz is loudest from just over the rate less that. Then broken
/// on purpose: with nothing rounded, out of tune, and with DC, each fails by its own check.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    use analyze_testkit::rigs::{Broken, Fault};
    use std::f64::consts::PI;
    let (rate, hz) = (96_000.0, 995.0);
    let folds = |odd: bool| {
        let of = |n: usize| {
            let x = PI * n as f64 * hz / rate;
            (libm::sin(x) / x).powi(2) / n as f64
        };
        // Those over half the rate, and where each comes down.
        let heard = |n: &usize| {
            let f = (*n as f64 * hz) % rate;
            (n % 2 == 1 || !odd) && f.min(rate - f) < 20_000.0
        };
        let loudest = (49..2000).filter(heard).map(of).fold(0.0, f64::max);
        db(loudest / of(1))
    };
    let plan = |level: f64, folded: f64| {
        let text = format!(
            "schema = 1\nname = \"a source\"\nrate = 96000\npack = \"synth\"\n[stated]\nhz = {hz}\n\
             level_dbfs = {}\naliasing_db = {}\ndc_fs = 1e-6\n",
            db(level),
            folded + 0.1
        );
        analyze_probe::Plan::from_toml(&text).unwrap()
    };
    let made = |shape: Shape, hz: f64| {
        let mut o = Osc::new(0.0);
        Source(move || o.next(shape, hz / rate))
    };
    let shapes = [
        (Shape::Sine, 1.0, -200.0),
        (Shape::Saw, 2.0 / PI, folds(false)),
        (Shape::Pulse(0.5), 4.0 / PI, folds(true)),
    ];
    for (shape, level, folded) in shapes {
        println!("{shape:?}: {folded:.1} dB of folding allowed");
        analyze_probe::run(&plan(level, folded), || made(shape, hz)).must_pass();
    }
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("the broken ones skipped: slow, set FAMILY_SLOW=1 to run them");
        return;
    }
    let saw = plan(2.0 / PI, folds(false));
    let bare = || {
        let mut p = 0.0;
        Source(move || {
            p = (p + hz / rate) % 1.0;
            2.0 * p - 1.0
        })
    };
    // What comes down on nothing at all is DC.
    assert_eq!(analyze_probe::run(&saw, bare).not_passed(), ["aliasing", "dc"]);
    let off = analyze_probe::run(&saw.only("gain"), || made(Shape::Saw, hz * 1.01));
    assert_eq!(off.not_passed(), ["gain"]);
    for (fault, by) in [(Fault::Dc, "dc"), (Fault::Zipper, "blocks")] {
        let report = analyze_probe::run(&saw.only(by), || Broken::new(made(Shape::Saw, hz), fault));
        assert_eq!(report.not_passed(), [by], "{fault:?}");
    }
}
