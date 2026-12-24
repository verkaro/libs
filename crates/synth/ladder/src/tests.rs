use analyze_testkit::db;
use analyze_testkit::measure::{spectrum, thd, tone};
use analyze_testkit::signal::{Rng, sine};

use super::*;

const RATE: u32 = 96_000;

fn run(f: &mut Ladder, x: &[f64], hz: f64, k: f64) -> Vec<f64> {
    let g = coef(hz, RATE as f64, k);
    x.iter().map(|v| f.run(*v, g, k)).collect()
}

/// The linear ladder's gain at `at`, from its impulse response.
fn gain(cutoff: f64, k: f64, at: f64) -> f64 {
    let n = 1 << 17;
    let mut x = vec![0.0; n];
    x[0] = 1.0;
    let y = run(&mut Ladder::linear(), &x, cutoff, k);
    tone(&y, at, RATE, 0, n).0 * n as f64 / 2.0
}

#[test]
fn the_cutoff_is_within_two_percent_where_it_says() {
    // With no feedback, four poles are each 3 dB down at the cutoff: a quarter in all.
    for hz in [30.0, 100.0, 440.0, 2000.0, 8000.0, 16_000.0] {
        assert!(gain(hz, 0.0, hz * 0.98) > 0.25, "{hz}");
        assert!(gain(hz, 0.0, hz * 1.02) < 0.25, "{hz}");
        assert!((gain(hz, 0.0, hz) - 0.25).abs() < 1e-3, "{hz}: {}", gain(hz, 0.0, hz));
    }
}

#[test]
fn it_falls_24_db_an_octave() {
    let off = db(gain(200.0, 0.0, 6400.0) / gain(200.0, 0.0, 3200.0));
    assert!((-24.6..-23.4).contains(&off), "{off}");
}

#[test]
fn the_bass_thins_as_the_feedback_rises() {
    for k in [0.0, 1.0, 2.0, 3.5] {
        let level = 1e-4;
        let y = run(&mut Ladder::new(), &vec![level; 96_000], 1000.0, k);
        let got = y[95_999] / level;
        assert!((got - 1.0 / (1.0 + k)).abs() < 1e-6, "{k}: {got}");
    }
}

/// The loop's own tone after `secs`, one second of it.
fn alone(hz: f64, k: f64, secs: usize) -> Vec<f64> {
    let mut f = Ladder::new();
    let g = coef(hz, RATE as f64, k);
    f.run(0.1, g, k);
    for _ in 0..secs * RATE as usize {
        f.run(0.0, g, k);
    }
    (0..RATE).map(|_| f.run(0.0, g, k)).collect()
}

fn peak(x: &[f64]) -> f64 {
    x.iter().fold(0.0f64, |a, v| a.max(v.abs()))
}

#[test]
fn it_oscillates_from_four_and_not_below() {
    assert!(peak(&alone(440.0, 3.9, 4)) < 1e-6);
    assert!(peak(&alone(440.0, 4.2, 4)) > 0.05);
}

#[test]
fn its_own_tone_is_on_the_key_over_five_octaves() {
    for k in [4.05, 4.2, 4.5] {
        for hz in [55.0, 110.0, 220.0, 440.0, 880.0, 1760.0] {
            let y = alone(hz, k, 6);
            let e = analyze_pitch::estimate(&y, RATE, hz * 0.7, hz * 1.3).expect("a tone");
            let cents = 1200.0 * (e.hz / hz).log2();
            assert!(cents.abs() < 10.0, "k {k}, {hz} Hz: {cents:.1} cents");
        }
    }
}

#[test]
fn its_own_tone_is_a_clean_sine() {
    let y = alone(1000.0, 4.2, 6);
    assert!(thd(&y, 1000.0, RATE, 0, RATE as usize) < 0.02, "{}", thd(&y, 1000.0, RATE, 0, RATE as usize));
}

#[test]
fn harder_drive_distorts_more() {
    let at = |amp: f64| {
        let x = sine(200.0, amp, 2 * RATE as usize, RATE);
        let y = run(&mut Ladder::new(), &x, 4000.0, 0.0);
        thd(&y, 200.0, RATE, RATE as usize, RATE as usize)
    };
    let (quiet, loud) = (at(0.05), at(1.5));
    assert!(quiet < 0.002 && loud > 20.0 * quiet, "{quiet} {loud}");
}

#[test]
fn it_holds_under_anything_thrown_at_it() {
    let mut r = Rng::new(5);
    let mut f = Ladder::new();
    let (mut hz, mut k, mut worst) = (1000.0, 0.0, 0.0f64);
    for n in 0..2_000_000 {
        if n % 97 == 0 {
            hz = 20.0 * 1500.0f64.powf(r.uniform());
            k = 5.0 * r.uniform();
        }
        let y = f.run(20.0 * (r.uniform() - 0.5), coef(hz, RATE as f64, k), k);
        worst = worst.max(y.abs());
    }
    assert!(worst.is_finite() && worst < 8.0, "{worst}");
    // And falls quiet after.
    for _ in 0..RATE {
        f.run(0.0, coef(1000.0, RATE as f64, 0.0), 0.0);
    }
    assert_eq!(f.run(0.0, coef(1000.0, RATE as f64, 0.0), 0.0), 0.0);
}

/// Kicked hard and left alone, it falls quiet with any feedback short of its own tone, however
/// high the cutoff. With one Newton step a sample it didn't: from 0.14 of the rate up it could
/// catch, and hold a tone of up to 5 or so for good (2026-12-23).
#[test]
fn it_never_catches_on_a_tone_below_self_oscillation() {
    let mut r = Rng::new(9);
    for part in [0.1, 0.14, 0.17, 0.2, 0.25, TOP] {
        for k in [1.0, 2.0, 3.0, 3.5, 3.9] {
            let g = coef(part, 1.0, k);
            for amp in [0.4, 1.0, 3.0, 10.0, 30.0, 100.0] {
                let mut f = Ladder::new();
                for n in 0..1500 {
                    let square = if n % 700 < 350 { amp } else { -amp };
                    f.run(if n < 750 { square } else { 2.0 * amp * (r.uniform() - 0.5) }, g, k);
                }
                for _ in 0..10_000 {
                    f.run(0.0, g, k);
                }
                let left = (0..200).fold(0.0f64, |a, _| a.max(f.run(0.0, g, k).abs()));
                assert!(left < 1e-6, "cutoff {part}, feedback {k}, kick {amp}: {left}");
            }
        }
    }
}

#[test]
fn the_fast_curves_are_near_the_real_ones() {
    for k in -100_000..=100_000 {
        let x = k as f64 * 1e-4;
        assert!((fast::tanh(x) - x.tanh()).abs() < 6e-6, "{x}");
        assert!(fast::tanh(x).abs() <= 1.0, "{x}");
    }
    for k in 0..=100_000 {
        let x = k as f64 * 0.3 * PI / 100_000.0;
        let off = (fast::tan(x) - x.tan()).abs() / x.tan().max(1e-12);
        assert!(k == 0 || off < 1e-9, "{x}: {off}");
    }
}

/// Milestone 1 of mogi's brief: a saw through the ladder renders to a WAV that measures in
/// tune and clean, at twice the rate and an ordinary drive (the crate's header has the figures
/// at other drives). Each case's floor is what's off the harmonics below 10 kHz.
#[test]
fn a_saw_through_it_renders_in_tune_and_clean() {
    let dir = core_scratch::Scratch::new("synth-ladder-saw");
    let path = dir.path().join("saw.wav");
    for (hz, cutoff, floor) in [(110.0, 2000.0, -80.0), (880.0, 8000.0, -60.0), (4186.0, 12_000.0, -55.0)] {
        let mut osc = synth_osc::Osc::new(0.0);
        let mut f = Ladder::new();
        let g = coef(cutoff, RATE as f64, 2.0);
        let mut down = dsp_resample::twice::Down::new();
        let y: Vec<f64> = (0..2 * 48_000)
            .map(|_| {
                let mut one = || f.run(0.3 * osc.next(synth_osc::Shape::Saw, hz / RATE as f64), g, 2.0);
                let (a, b) = (one(), one());
                down.pair(a, b)
            })
            .collect();
        let _ = std::fs::remove_file(&path);
        let mut w = file_wav::Writer::create(&path, 48_000, file_wav::Format::F32).unwrap();
        w.write_f64(&y).unwrap();
        w.close().unwrap();
        let back = file_wav::Reader::open(&path).unwrap().read_channels_f64().unwrap().remove(0);
        let steady = &back[48_000..];
        let e = analyze_pitch::estimate(steady, 48_000, hz * 0.7, hz * 1.3).expect("a tone");
        let cents = 1200.0 * (e.hz / hz).log2();
        assert!(cents.abs() < 1.0, "{hz}: {cents:.2} cents");
        // A second of whole hertz: a bin is 1 Hz.
        let s = spectrum(steady);
        let off = (20..10_000).filter(|k| k % hz as usize != 0).fold(0.0f64, |a, k| a.max(s[k]));
        let level = db(off / s[hz as usize]);
        assert!(level < floor, "{hz}: {level:.1} dB");
    }
}

/// The ladder with its curves out, at a cutoff and a feedback.
struct Straight([Ladder; 2], f64, f64);

impl analyze_testkit::rigs::Unit for Straight {
    fn process(&mut self, x: &mut [f64]) {
        x.iter_mut().for_each(|v| *v = self.0[0].run(*v, self.1, self.2));
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        r.iter_mut().for_each(|v| *v = self.0[1].run(*v, self.1, self.2));
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

/// assay's `eq` pack on the linear ladder, against four one-pole stages in a loop as they're written down:
/// `1 / ((1 + s)⁴ + k)`, `s = j·tan(πf / rate) / tan(πf₀ / rate)`. One tuned 1% off fails by its response.
#[test]
fn the_eqs_pack_passes_on_the_linear_ladder() {
    let (cutoff, k) = (1000.0, 1.0);
    let at = |hz: f64| {
        let w = libm::tan(PI * hz / RATE as f64) / libm::tan(PI * cutoff / RATE as f64);
        // (1 + jw)², and that squared.
        let (a, b) = (1.0 - w * w, 2.0 * w);
        let (re, im) = (a * a - b * b + k, 2.0 * a * b);
        -10.0 * libm::log10(re * re + im * im)
    };
    let curve: String =
        [20.0, 200.0, 700.0, 1000.0, 1500.0, 4000.0].map(|hz| format!("[{hz}, {}],", at(hz))).concat();
    let text = format!(
        "schema = 1\nname = \"the ladder, linear\"\nrate = {RATE}\npack = \"eq\"\n[stated]\ncurve = [{curve}]\n"
    );
    let plan = analyze_probe::Plan::from_toml(&text).unwrap();
    let made = |hz: f64| Straight([Ladder::linear(); 2], coef(hz, RATE as f64, k), k);
    analyze_probe::run(&plan, || made(cutoff)).must_pass();
    assert_eq!(analyze_probe::run(&plan, || made(cutoff * 1.01)).not_passed(), ["response"]);
}
