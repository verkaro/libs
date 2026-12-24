//! Drive's checks (`BRIEF-futz-drive.md`, section 7), by hand until assay runs them.

use super::*;
use analyze_testkit::corpus::{impacts, speech};
use analyze_testkit::measure::{
    self, dc, loop_area, null, peak, thd, tone, worst_product, worst_product_below,
};
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::sine;
use analyze_testkit::{db, level};
use std::f64::consts::PI;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];
/// Where a 1 kHz tone's folded harmonics miss its own harmonics (at 48 kHz they can't be told).
const R: u32 = 44_100;

impl rigs::Unit for Drive {
    fn process(&mut self, x: &mut [f64]) {
        Drive::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Drive::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        self.readouts().gr_db
    }
}

fn with(voicing: Voicing, drive: f64) -> Settings {
    Settings { voicing, drive, ..Settings::default() }
}

fn unit(rate: u32, s: &Settings) -> Drive {
    let mut u = Drive::new(rate as f64);
    u.set(s);
    u
}

fn through(rate: u32, s: &Settings, x: &[f64]) -> Vec<f64> {
    let mut y = x.to_vec();
    let mut u = unit(rate, s);
    y.chunks_mut(1024).for_each(|c| u.process(c));
    y
}

/// A second of a sine through the unit, once it has run half a second.
fn settled(rate: u32, s: &Settings, hz: f64, amp: f64) -> Vec<f64> {
    let n = rate as usize;
    through(rate, s, &sine(hz, amp, n + n / 2, rate)).split_off(n / 2)
}

/// Each harmonic's level against the fundamental's, dB, from the second up.
fn harmonics(y: &[f64], hz: f64, rate: u32) -> Vec<(usize, f64)> {
    let h = measure::harmonics(y, hz, rate, 0, y.len(), usize::MAX);
    (2..).zip(&h[1..]).map(|(n, (a, _))| (n, db(a / h[0].0))).collect()
}

/// What the unit should be, written out plainly: `twice` three times up, the curve averaged, and
/// back. `None` is the dry trip.
fn trip(x: &[f64], k: f64, bend: Option<Bend>) -> Vec<f64> {
    let mut u = x.to_vec();
    for _ in 0..3 {
        let mut up = vec![0.0; 2 * u.len()];
        Up::new().run(&u, &mut up);
        u = up;
    }
    if let Some(b) = bend {
        let mut last = 0.0;
        for v in u.iter_mut() {
            let w = b.average(k, last, None, *v).0;
            (last, *v) = (*v, w);
        }
    }
    for _ in 0..3 {
        let mut down = vec![0.0; u.len() / 2];
        Down::new().run(&u, &mut down);
        u = down;
    }
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("drive", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    assert_eq!((s.on, s.voicing, s.drive, s.bias), (true, Voicing::Soft, 12.0, 0.3));
    assert_eq!((s.output, s.mix), (0.0, 100.0));
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        assert!(s.set_by_id(c.id, c.default));
    }
    assert!(!s.set_by_id("tone", 1.0) && s.get("tone").is_none());
    let parse = |id, text| dsp_control::find(controls(), id).unwrap().parse(text);
    assert_eq!(parse("voicing", "hard"), Some(2.0));
    assert_eq!(parse("drive", "18 dB"), Some(18.0));
    assert!(s.set_by_id("voicing", 2.0) && s.voicing == Voicing::Hard);
    let t = Settings { drive: 99.0, bias: -1.0, output: -99.0, mix: f64::NAN, ..s }.held();
    assert_eq!((t.drive, t.bias, t.output, t.mix), (30.0, 0.0, -24.0, 100.0));
}

#[test]
fn out_is_the_input_to_the_bit() {
    let x = speech(110.0, 1.0, 1.0, 0.2, 48_000, 5);
    let s = Settings { on: false, output: 24.0, ..with(Voicing::Fold, 30.0) };
    assert!(same(&x, &through(48_000, &s, &x)));
}

#[test]
fn mix_0_is_the_round_trip_to_the_bit() {
    let x = speech(110.0, 1.0, 1.0, 0.2, 48_000, 5);
    for v in Voicing::ALL {
        let y = through(48_000, &Settings { mix: 0.0, ..with(v, 24.0) }, &x);
        assert!(same(&y, &trip(&x, 1.0, None)), "{v:?}");
    }
}

/// The unit against its own method written out, so what it keeps from one sample to the next
/// changes no bit. Lopsided's has its blocker besides, and is checked by its figures.
#[test]
fn the_unit_is_its_method_to_the_bit() {
    let x = speech(110.0, 1.0, 1.0, 0.2, 48_000, 6);
    for v in [Voicing::Soft, Voicing::Hard, Voicing::Fold] {
        let s = with(v, 18.0);
        assert!(same(&through(48_000, &s, &x), &trip(&x, db_to_gain(18.0), Some(s.bend()))), "{v:?}");
    }
}

#[test]
fn a_quiet_tone_passes_as_it_came() {
    for rate in [44_100, 96_000] {
        for v in Voicing::ALL {
            let a = level(-60.0);
            let g = db(tone(&settled(rate, &with(v, 20.0), 1000.0, a), 1000.0, rate, 0, rate as usize).0 / a);
            assert!(g.abs() < 0.01, "{v:?} at {rate}: {g}");
        }
    }
}

#[test]
fn hard_and_fold_are_clean_below_the_knee() {
    for v in [Voicing::Hard, Voicing::Fold] {
        let y = settled(R, &with(v, 20.0), 1000.0, level(-30.0));
        let t = db(thd(&y, 1000.0, R, 0, y.len()));
        assert!(t < -140.0, "{v:?}: {t}");
    }
}

/// `k²A²/12` and `k·t·A/2`, from the Taylor series of tanh.
#[test]
fn the_small_signal_harmonics_are_the_series() {
    let y = settled(R, &with(Voicing::Soft, 20.0), 1000.0, level(-40.0));
    let h3 = harmonics(&y, 1000.0, R)[1].1;
    assert!((h3 + 61.6).abs() < 0.2, "H3 {h3}");
    let s = Settings { bias: 0.5, ..with(Voicing::Lopsided, 20.0) };
    let h2 = harmonics(&settled(R, &s, 1000.0, level(-40.0)), 1000.0, R)[0].1;
    assert!((h2 + 32.7).abs() < 0.2, "H2 {h2}");
}

/// The Fourier series of a clipped sine, the clip a fifth of the way up it.
#[test]
fn a_hard_clips_fundamental_and_third_are_the_series() {
    let a = level(-6.0);
    let y = settled(R, &with(Voicing::Hard, 20.0), 1000.0, a);
    let h1 = db(tone(&y, 1000.0, R, 0, y.len()).0 / a);
    let h3 = harmonics(&y, 1000.0, R)[1].1;
    assert!((h1 + 11.94).abs() < 0.05, "H1 {h1}");
    assert!((h3 + 10.0).abs() < 0.1, "H3 {h3}");
}

#[test]
fn the_symmetric_voicings_make_odd_harmonics_only() {
    for v in [Voicing::Soft, Voicing::Hard, Voicing::Fold] {
        let y = settled(R, &with(v, 20.0), 1000.0, level(-6.0));
        for (n, h) in harmonics(&y, 1000.0, R) {
            assert!(n % 2 == 1 || h < -120.0, "{v:?} H{n}: {h}");
        }
    }
}

/// 1 kHz from −80 to 0 dBFS at 12 dB of drive. Fold's doesn't only rise (its fundamental all but
/// goes near −4 dBFS, and comes back), so it's held to the bare curve's own (Warren, 2026-12-19).
#[test]
fn thd_rises_with_level() {
    for v in Voicing::ALL {
        let s = with(v, 12.0);
        let mut last = 0.0;
        for d in -80..=0 {
            let a = level(d as f64);
            // A tenth of a second, once it has run as long (lopsided's blocker wants half a second).
            let (n, from) = (R as usize / 10, R as usize / if v == Voicing::Lopsided { 2 } else { 10 });
            let y = through(R, &s, &sine(1000.0, a, from + n, R));
            let t = thd(&y, 1000.0, R, from, n);
            if v == Voicing::Fold {
                // The bare curve at 1,000 samples a cycle, as many harmonics counted.
                let k = db_to_gain(12.0);
                let bare: Vec<f64> =
                    (0..1000).map(|i| curve::fold(k, a * libm::sin(2.0 * PI * i as f64 / 1000.0))).collect();
                let h = |n: usize| tone(&bare, n as f64, 1000, 0, 1000).0;
                let want = libm::sqrt((2..=22).map(|n| h(n) * h(n)).sum::<f64>()) / h(1);
                assert!((t - want).abs() < 1e-9 + 0.02 * want, "{v:?} at {d}: {t} against {want}");
            } else {
                // Under the knee a hard clip's is the arithmetic's, which rises and falls.
                assert!(t > last || t < 1e-12, "{v:?} at {d}: {t} after {last}");
            }
            last = t;
        }
    }
}

/// The most lopsided lifts a level, dB (`the_lopsided_lift_is_measured`, in the curves' tests).
fn lift(v: Voicing, bias: f64) -> f64 {
    match (v, bias) {
        (Voicing::Lopsided, 0.3) => 0.579,
        (Voicing::Lopsided, 0.5) => 1.574,
        (Voicing::Lopsided, _) => panic!("not measured"),
        _ => 0.0,
    }
}

/// Every 50 ms: the RMS against the input's, and the peak against the dry trip's, whose phase is
/// the same (Warren, 2026-12-19). The trip alone lifts a sharp hit's peak, curve or none. And
/// lopsided's peaks have 0.4 dB over its curve's lift, not 0.1 (Warren, 2026-12-19): in the quiet tail
/// of a hard hit its DC blocker is still settling.
fn never_louder(v: Voicing) {
    let rate = 48_000;
    let win = rate as usize / 20;
    let rms = |x: &[f64]| libm::sqrt(x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64);
    let (mut most, mut trips) = (-300.0f64, -300.0f64);
    for x in [speech(110.0, 1.0, 2.0, 0.2, rate, 3), impacts(1.0, 2.0, rate, 4)] {
        for d in [-40.0, -20.0, -10.0, 0.0] {
            let x: Vec<f64> = x.iter().map(|v| v * level(d)).collect();
            let dry = trip(&x, 1.0, None);
            let windows = |y: &[f64]| -> Vec<(f64, f64)> {
                y[LATENCY..].chunks_exact(win).map(|w| (peak(w), rms(w))).collect()
            };
            let source: Vec<f64> = x.chunks_exact(win).map(rms).collect();
            let dry = windows(&dry);
            for (a, b) in dry.iter().zip(x.chunks_exact(win)).filter(|(_, b)| peak(b) > 0.0) {
                trips = trips.max(db(a.0 / peak(b)));
            }
            let biases: &[f64] = if v == Voicing::Lopsided { &[0.3, 0.5] } else { &[0.3] };
            for (&bias, drive) in biases.iter().flat_map(|b| [0.0, 12.0, 24.0].map(|d| (b, d))) {
                let y = windows(&through(rate, &Settings { bias, ..with(v, drive) }, &x));
                for ((y, dry), source) in y.iter().zip(&dry).zip(&source).filter(|(_, s)| **s > 0.0) {
                    let (p, r) = (db(y.0 / dry.0) - lift(v, bias), db(y.1 / source) - lift(v, bias));
                    most = most.max(p);
                    let room = if v == Voicing::Lopsided { 0.4 } else { 0.1 };
                    assert!(p <= room, "{v:?} {drive} dB, bias {bias}, at {d}: peak {p:+.3}");
                    assert!(r <= 0.1, "{v:?} {drive} dB, bias {bias}, at {d}: RMS {r:+.3}");
                }
            }
        }
    }
    eprintln!(
        "{v:?}: peaks {most:+.3} dB past the curve's lift, at most; the dry trip's {trips:+.3} past the input's"
    );
}

#[test]
fn it_is_never_louder() {
    for v in [Voicing::Soft, Voicing::Hard, Voicing::Fold] {
        never_louder(v);
    }
}

#[test]
fn lopsided_is_louder_by_no_more_than_its_curve() {
    never_louder(Voicing::Lopsided);
}

/// The input and the output aligned to the declared latency: a 20 Hz sine at −1 dBFS, one cycle
/// once it has run two seconds.
fn loop_of(s: &Settings) -> (Vec<f64>, Vec<f64>) {
    let (cycle, from) = (R as usize / 20, 2 * R as usize);
    let x = sine(20.0, level(-1.0), from + 2 * cycle, R);
    let y = through(R, s, &x);
    (x[from..from + cycle].to_vec(), y[from + LATENCY..from + LATENCY + cycle].to_vec())
}

#[test]
fn the_loop_is_shut_but_for_the_blocker() {
    for v in [Voicing::Soft, Voicing::Hard, Voicing::Fold] {
        let (x, y) = loop_of(&with(v, 20.0));
        let a = loop_area(&x, &y);
        eprintln!("{v:?}: the loop's area {a:.2e}");
        assert!(a < 3e-3, "{v:?}: {a}");
    }
    // Lopsided's is the blocker's: the fundamental of the bare curve, turned by the high-pass.
    let (drive, amp) = (20.0, level(-1.0));
    let s = with(Voicing::Lopsided, drive);
    let (x, y) = loop_of(&s);
    let bare: Vec<f64> = x.iter().map(|&x| s.bend().f(db_to_gain(drive), x)).collect();
    let y1 = tone(&bare, 20.0, R, 0, bare.len()).0;
    let h = First::highpass(HIGHPASS, R as f64);
    let w = 2.0 * PI * 20.0 / R as f64;
    let (c, d) = (libm::cos(w), libm::sin(w));
    let turn = libm::atan2(-h.b1 * d, h.b0 + h.b1 * c) - libm::atan2(-h.a1 * d, 1.0 + h.a1 * c);
    let want = PI * amp * y1 * h.gain(20.0, R as f64) * libm::sin(turn);
    let got = loop_area(&x, &y);
    eprintln!("lopsided: the loop's area {got:.4e}, the blocker's {want:.4e}, {:.2}°", turn.to_degrees());
    assert!((got / want - 1.0).abs() < 0.1, "{got} against {want}");
}

#[test]
fn the_fold_is_drawn_on_the_loop() {
    let (x, y) = loop_of(&with(Voicing::Fold, 6.0));
    let want: Vec<f64> = x.iter().map(|&x| curve::fold(db_to_gain(6.0), x)).collect();
    let off = null(&y, &want);
    eprintln!("the fold's transfer within {off:.2e}");
    assert!(off < 1e-3, "{off}");
}

#[test]
fn lopsided_leaves_no_dc() {
    let s = Settings { bias: 0.5, ..with(Voicing::Lopsided, 24.0) };
    let y = through(R, &s, &sine(1000.0, level(-6.0), 3 * R as usize, R));
    let left = db(dc(&y[2 * R as usize..]).abs().max(1e-15));
    // And it had some to take out.
    let first = db(dc(&y[..R as usize / 100]).abs());
    eprintln!("lopsided's DC: {first:.1} dBFS in the first 10 ms, {left:.1} after 2 s");
    assert!(first > -60.0 && left < -120.0, "{first}, {left}");
}

/// The worst product under 20 kHz, and to Nyquist, dBFS, for a tone at −6 dBFS that has run
/// `run` seconds: read over a second.
fn folded(rate: u32, s: &Settings, hz: f64, run: f64) -> (f64, f64) {
    let (n, from) = (rate as usize, (run * rate as f64) as usize);
    let y = through(rate, s, &sine(hz, level(-6.0), from + n, rate)).split_off(from);
    let h = tone(&y, hz, rate, 0, n).0;
    let at = |r: (f64, f64)| db(r.0 * h);
    (at(worst_product_below(&y, hz, rate, 2, 20_000.0)), at(worst_product(&y, hz, rate, 2)))
}

/// The ceilings under 20 kHz, dBFS, for inputs to 5 kHz and to 10: the brief's starting figures.
fn ceilings(v: Voicing) -> (f64, f64) {
    match v {
        Voicing::Soft | Voicing::Lopsided => (-90.0, -90.0),
        Voicing::Hard => (-75.0, -60.0),
        Voicing::Fold => (-65.0, -50.0),
    }
}

/// What was measured at 24 dB of drive and under on every 100 Hz at 44.1 kHz (2026-12-19), and 3 dB:
/// far under the ceilings, which hard and fold would meet with no averaging at all.
fn as_built(v: Voicing) -> (f64, f64) {
    let (low, high) = match v {
        Voicing::Soft => (-157.3, -117.1),
        Voicing::Lopsided => (-156.7, -115.4),
        Voicing::Hard => (-103.0, -91.6),
        Voicing::Fold => (-93.0, -76.5),
    };
    (low + 3.0, high + 3.0)
}

/// Every tone at 12, 18 and 24 dB of drive held to the ceilings and to what was built, 30 dB only
/// printed.
fn aliasing(rate: u32, v: Voicing, tones: &[f64]) {
    // Lopsided's blocker takes a second to settle out of the reading.
    let run = if v == Voicing::Lopsided { 1.2 } else { 0.1 };
    for drive in [12.0, 18.0, 24.0, 30.0] {
        let s = Settings { bias: 0.5, ..with(v, drive) };
        let mut worst = [(-999.0, 0.0); 4];
        for &hz in tones {
            let (under, all) = folded(rate, &s, hz, run);
            let (low, high) = ceilings(v);
            let (low, high) = (low.min(as_built(v).0), high.min(as_built(v).1));
            let ceiling = if hz <= 5000.0 { low } else { high };
            assert!(drive > 24.0 || under < ceiling, "{v:?} {drive} dB, {hz} Hz at {rate}: {under:.1}");
            let i = usize::from(hz > 5000.0);
            for (w, got) in [(i, under), (i + 2, all)] {
                if got > worst[w].0 {
                    worst[w] = (got, hz);
                }
            }
        }
        eprintln!(
            "{v:?} {drive} dB at {rate}, under 20 kHz: to 5 kHz {:.1} (at {}), to 10 {:.1} (at {}); to Nyquist {:.1}, {:.1}",
            worst[0].0, worst[0].1, worst[1].0, worst[1].1, worst[2].0, worst[3].0
        );
    }
}

/// The worst of each voicing's on the 100 Hz grid below. None divides its rate: there, what folds
/// lands on the harmonics and can't be told from them.
fn what_folds(v: Voicing) {
    aliasing(44_100, v, &[1000.0, 4700.0, 5000.0, 7400.0, 9600.0, 10_000.0]);
    aliasing(48_000, v, &[4999.0, 9601.0]);
    aliasing(96_000, v, &[9601.0]);
}

#[test]
fn what_folds_stays_under_the_ceilings_soft() {
    what_folds(Voicing::Soft);
}
#[test]
fn what_folds_stays_under_the_ceilings_lopsided() {
    what_folds(Voicing::Lopsided);
}
#[test]
fn what_folds_stays_under_the_ceilings_hard() {
    what_folds(Voicing::Hard);
}
#[test]
fn what_folds_stays_under_the_ceilings_fold() {
    what_folds(Voicing::Fold);
}

#[test]
fn what_folds_stays_under_the_ceilings_at_every_100_hz() {
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("skipped: slow, set FAMILY_SLOW=1 to run it");
        return;
    }
    let tones: Vec<f64> = (10..=100).map(|k| k as f64 * 100.0).filter(|hz| 44_100.0 % hz != 0.0).collect();
    for v in Voicing::ALL {
        aliasing(44_100, v, &tones);
    }
}

#[test]
fn it_is_as_late_as_it_says() {
    for rate in RATES {
        // The dry trip and the driven, by their phase at 100 Hz.
        let late = |mix: f64| {
            let y = settled(rate, &Settings { mix, ..with(Voicing::Hard, 0.0) }, 100.0, 0.5);
            let x = sine(100.0, 0.5, rate as usize * 3 / 2, rate).split_off(rate as usize / 2);
            let phase = |x: &[f64]| tone(x, 100.0, rate, 0, rate as usize).1;
            (phase(&x) - phase(&y)) / (2.0 * PI * 100.0 / rate as f64)
        };
        let (dry, wet) = (late(0.0), late(100.0));
        eprintln!("{rate}: {dry:.3} samples late dry, {wet:.3} driven");
        assert!((wet - LATENCY as f64).abs() < 0.15, "{rate}: {wet}");
        assert!((wet - dry - 1.0 / 16.0).abs() < 0.001, "{rate}: {}", wet - dry);
    }
}

/// Dry and driven are a sixteenth of a sample apart, so a blend of the two doesn't comb: a tone
/// below the knee keeps its level at any mix, to the averaging's own droop.
#[test]
fn a_blend_does_not_comb() {
    let rate = 48_000;
    for hz in [100.0, 1000.0, 5000.0, 10_000.0, 20_000.0] {
        let at = |mix: f64| {
            let y = settled(rate, &Settings { mix, ..with(Voicing::Hard, 0.0) }, hz, 0.1);
            db(tone(&y, hz, rate, 0, y.len()).0 / 0.1)
        };
        let (dry, half, wet) = (at(0.0), at(50.0), at(100.0));
        eprintln!("{hz} Hz: dry {dry:+.4}, half {half:+.4}, driven {wet:+.4} dB");
        // The average of two samples 1/8 apart: `cos θ`, and `θ` late.
        let t = PI * hz / (8.0 * rate as f64);
        let (c, s) = (libm::cos(t), libm::sin(t));
        let blend = 0.5 * (1.0 + c * c).hypot(c * s);
        assert!(dry.abs() < 0.001, "{hz}: {dry}");
        assert!((wet - db(c)).abs() < 0.001, "{hz}: {wet} against {}", db(c));
        assert!((half - db(blend)).abs() < 0.001, "{hz}: {half} against {}", db(blend));
        assert!(half.abs() < 0.1, "{hz}: {half}");
    }
}

#[test]
fn the_tail_is_short() {
    let rate = 48_000;
    let stop = rate as usize;
    for v in Voicing::ALL {
        let mut x = sine(60.0, 1.0, stop, rate);
        x.resize(3 * stop, 0.0);
        let y = through(rate, &Settings { bias: 0.5, ..with(v, 24.0) }, &x);
        let floor = level(-60.0) * peak(&y[..stop]);
        let ends = y.iter().rposition(|v| v.abs() > floor).unwrap() as f64 / rate as f64 - 1.0;
        eprintln!("{v:?}: 60 dB down {:.1} ms after the sound stops", ends * 1000.0);
        assert!(ends < if v == Voicing::Lopsided { 0.5 } else { 0.005 }, "{v:?}: {ends}");
    }
}

#[test]
fn the_readouts() {
    let mut u = unit(48_000, &with(Voicing::Hard, 20.0));
    // Four samples, two past the knee at 0.1.
    u.process(&mut [0.05, -0.5, 0.2, 0.0]);
    let r = u.readouts();
    assert!((r.in_peak_db + 6.0206).abs() < 1e-3, "{r:?}");
    assert_eq!((r.gr_db, r.drive_db, r.bent), (0.0, 20.0, 0.5));
    u.process2(&mut [0.5, 0.5], &mut [0.0, 0.0]);
    assert_eq!(u.readouts().bent, 0.5);
    u.process(&mut []);
    assert_eq!((u.readouts().bent, u.readouts().in_peak_db), (0.0, -300.0));
}

#[test]
fn each_channel_is_on_its_own() {
    let rate = 48_000;
    let s = with(Voicing::Lopsided, 18.0);
    let (l, r) = (speech(110.0, 0.9, 1.0, 0.2, rate, 1), impacts(0.8, 1.0, rate, 2));
    let (mut a, mut b) = (l.clone(), r.clone());
    unit(rate, &s).process2(&mut a, &mut b);
    assert!(same(&a, &through(rate, &s, &l)) && same(&b, &through(rate, &s, &r)));
}

#[test]
fn the_same_bits_at_any_block_size() {
    for rate in RATES {
        let (l, r) = (speech(110.0, 0.9, 1.0, 0.2, rate, 1), impacts(0.8, 1.0, rate, 2));
        let apply = |u: &mut Drive, at: usize| {
            if at.is_multiple_of(1024) {
                let i = at / 1024;
                u.set(&Settings {
                    on: i % 13 != 6,
                    voicing: Voicing::ALL[i / 2 % 4],
                    drive: (i % 11) as f64 * 3.0,
                    bias: (i % 6) as f64 * 0.1,
                    output: (i % 5) as f64 * -2.0,
                    mix: (i % 4) as f64 * 33.0,
                });
            }
        };
        rigs::blocks(|| unit(rate, &with(Voicing::Lopsided, 12.0)), apply, &l, &r);
    }
}

fn finite(rate: u32, v: Voicing) {
    rigs::finite(|| unit(rate, &Settings { bias: 0.5, output: 24.0, ..with(v, 30.0) }), rate);
}

#[test]
fn every_output_is_finite() {
    for v in Voicing::ALL {
        finite(48_000, v);
    }
}

/// The voicing with the most to go wrong, at the other rates.
#[test]
fn every_output_is_finite_at_the_other_rates() {
    finite(44_100, Voicing::Lopsided);
    finite(96_000, Voicing::Lopsided);
}

fn held(base: Settings, id: &str, path: &[f64], between: &[f64]) {
    let at = |v: f64| {
        let mut s = base;
        s.set_by_id(id, v);
        s
    };
    for rate in RATES {
        rigs::held_key_between(
            || unit(rate, &base),
            |u, v| u.set(&at(v)),
            |u, v| {
                assert!(u.settled(), "{id}: settled 50 ms after");
                assert_eq!(u.settings(), at(v), "{id}: the last setting holds");
            },
            rate,
            path,
            between,
            &format!("{id}, {:?}", base.voicing),
        );
    }
}

/// Each setting moved across its range at once on a steady 0.55, which a hard clip at 20 dB holds to
/// 0.1: the output goes there evenly over 5 ms (a ramp) or 10 (a crossfade), and no faster.
#[test]
fn a_setting_moves_over_its_ramp() {
    let rate = 48_000;
    let base = with(Voicing::Hard, 20.0);
    for (id, to, ms) in
        [("output", 20.0, 5), ("mix", 0.0, 5), ("drive", 6.5, 5), ("voicing", 3.0, 10), ("in", 0.0, 10)]
    {
        let mut u = unit(rate, &base);
        u.process(&mut vec![0.55; 4800]);
        let mut s = base;
        s.set_by_id(id, to);
        u.set(&s);
        let mut y = vec![0.55; 4800];
        u.process(&mut y);
        let n = ms * 48;
        let (was, is) = (0.1, y[4799]);
        // The drive goes evenly in dB, so its steps grow; the rest go in a line.
        let even =
            if id == "drive" { is * (1.0 - level(-13.5 / n as f64)) } else { (is - was).abs() / n as f64 };
        let most = y.windows(2).map(|w| (w[1] - w[0]).abs()).fold((y[0] - was).abs(), f64::max);
        // The drive and the voicing move between the half-bands, which ring a quarter over the line
        // where it starts. With no ramp at all it's hundreds of times the line.
        let room = if matches!(id, "drive" | "voicing") { 1.3 } else { 1.0 + 1e-9 };
        assert!(most <= room * even, "{id}: a step of {most:e} against {even:e}");
        let done = y.iter().rposition(|v| (v - is).abs() > 0.01 * (is - was).abs()).unwrap();
        assert!(done.abs_diff(n) < 12, "{id}: there after {done} samples, not {n}");
    }
}

/// Hard and fold step most, and are brightest, in the middle of the drive's range with nothing
/// moving, so their sweeps are held to every 2 dB still, not the ends alone (Warren, 2026-12-19).
fn held_drive(v: Voicing) {
    let between: Vec<f64> = match v {
        Voicing::Soft | Voicing::Lopsided => vec![],
        Voicing::Hard | Voicing::Fold => (1..15).map(|i| 2.0 * i as f64).collect(),
    };
    held(with(v, 12.0), "drive", &rigs::grid(controls(), "drive"), &between);
}

#[test]
fn a_held_drive_glides_soft() {
    held_drive(Voicing::Soft);
}
#[test]
fn a_held_drive_glides_lopsided() {
    held_drive(Voicing::Lopsided);
}
#[test]
fn a_held_drive_glides_hard() {
    held_drive(Voicing::Hard);
}
#[test]
fn a_held_drive_glides_fold() {
    held_drive(Voicing::Fold);
}

#[test]
fn a_held_key_glides() {
    held(with(Voicing::Soft, 12.0), "voicing", &[0.0, 1.0, 2.0, 3.0, 2.0, 1.0], &[]);
    for (v, id) in [(Voicing::Lopsided, "bias"), (Voicing::Soft, "output"), (Voicing::Soft, "mix")] {
        held(with(v, 12.0), id, &rigs::grid(controls(), id), &[]);
    }
}

#[test]
fn a_tail_to_silence_takes_no_longer() {
    let rate = 48_000;
    let mut u = unit(rate, &with(Voicing::Lopsided, 20.0));
    rigs::tail(&mut u, &speech(110.0, 0.9, 1.0, 0.2, rate, 9), rate);
    assert!(u.channels.iter().flat_map(|c| c.hp).all(|v| v == 0.0 || v.abs() >= FLUSH), "flushed");
}

/// assay's `distortion` pack on the soft curve, with the loop that Drive's brief allows for its round trip;
/// and on the same broken on purpose, each fault failing by the check that's for it. A lopsided curve that
/// says it's the same both ways up is found out too.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    use rigs::{Broken, Fault};
    let plan = analyze_probe::Plan::from_toml(
        r#"
        schema = 1
        name = "Drive, soft"
        rate = 44100
        pack = "distortion"
        [stated]
        symmetric_at_dbfs = -6
        [[check]]
        measure = "hysteresis"
        expect = { max = 3e-3 }
        why = "the brief's starting figure: 4x and back isn't a pure delay"
        "#,
    )
    .unwrap();
    let soft = || unit(R, &with(Voicing::Soft, 12.0));
    analyze_probe::run(&plan, soft).must_pass();
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("the broken ones skipped: slow, set FAMILY_SLOW=1 to run them");
        return;
    }
    for (fault, by) in [
        (Fault::Click, "clicks"),
        (Fault::Zipper, "blocks"),
        (Fault::Quiet, "finite"),
        (Fault::Dc, "dc"),
        (Fault::Folds, "aliasing"),
    ] {
        let report = analyze_probe::run(&plan.only(by), || Broken::new(soft(), fault));
        assert_eq!(report.not_passed(), [by], "{fault:?}");
    }
    let lopsided = Settings { bias: 0.5, ..with(Voicing::Lopsided, 12.0) };
    let report = analyze_probe::run(&plan.only("even_odd"), || unit(R, &lopsided));
    assert_eq!(report.not_passed(), ["even_odd"]);
}

#[test]
fn its_facts_hold() {
    let out = Settings { on: false, ..with(Voicing::Hard, 12.0) };
    assert_eq!(unit(48_000, &out).facts(), Facts::THROUGH, "out, it isn't late");
    // The round trip is the same samples at any rate; only lopsided's blocker goes by the clock.
    let at = |v, drive, mix| Settings { mix, bias: 0.5, ..with(v, drive) };
    let mut sets =
        vec![(44_100, at(Voicing::Lopsided, 20.0, 100.0)), (96_000, at(Voicing::Lopsided, 20.0, 100.0))];
    sets.extend(Voicing::ALL.map(|v| (48_000, at(v, 20.0, 100.0))));
    sets.extend([(0.0, 100.0), (30.0, 100.0), (20.0, 0.0)].map(|(d, m)| (48_000, at(Voicing::Hard, d, m))));
    for (rate, s) in sets {
        analyze_probe::facts_hold(|| unit(rate, &s), rate).unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
    }
}

/// `idle` says what the sound says: where a control's idle, no setting of it moves a bit, and where it
/// isn't, one does (`BRIEF-core-resolve.md`, step 2).
#[test]
fn the_bias_is_idle_but_in_lopsided() {
    use dsp_control::Stage;
    let x = speech(110.0, 1.0, 0.2, 0.2, 48_000, 5);
    for v in Voicing::ALL {
        let s = with(v, 18.0);
        let idle = <Drive as Stage>::idle(&s, "bias");
        let moves = !same(
            &through(48_000, &Settings { bias: 0.0, ..s }, &x),
            &through(48_000, &Settings { bias: 0.5, ..s }, &x),
        );
        assert_eq!(idle.is_none(), moves, "{v:?}");
        if let Some(wake) = idle {
            let c = dsp_control::find(controls(), wake.control).unwrap();
            let mut awake = s;
            assert!(awake.set_by_id(wake.control, c.read(wake.control, wake.position).unwrap()));
            assert_eq!(<Drive as Stage>::idle(&awake, "bias"), None);
        }
        for c in controls().iter().filter(|c| c.id != "bias") {
            assert_eq!(<Drive as Stage>::idle(&s, c.id), None, "{}", c.id);
        }
    }
}

#[test]
fn the_mix_is_a_percentage() {
    let mix = dsp_control::find(controls(), "mix").unwrap();
    assert_eq!(
        (mix.format(50.0).as_str(), mix.parse("50"), mix.read("mix", "50 %")),
        ("50 %", Some(50.0), Ok(50.0))
    );
    let drive = dsp_control::find(controls(), "drive").unwrap();
    assert_eq!(drive.parse_held("40"), Some((30.0, true)));
    assert_eq!(
        drive.read("grit.drive", "40 dB").unwrap_err(),
        "grit.drive = 40 dB is over the most it goes, +30.0 dB"
    );
    let output = dsp_control::find(controls(), "output").unwrap();
    assert_eq!(output.parse_held("+3"), Some((3.0, false)));
}
