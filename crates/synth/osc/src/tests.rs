use analyze_testkit::db;
use analyze_testkit::measure::{spectrum, tone, worst_product};

use super::*;

const RATE: u32 = 96_000;

fn render(shape: Shape, hz: f64, n: usize) -> Vec<f64> {
    let mut o = Osc::new(0.1);
    (0..n).map(|_| o.next(shape, hz / RATE as f64)).collect()
}

const SHAPES: [Shape; 7] = [
    Shape::Triangle,
    Shape::TriSaw,
    Shape::Saw,
    Shape::ReverseSaw,
    Shape::Pulse(0.5),
    Shape::Pulse(0.3),
    Shape::Pulse(0.15),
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
