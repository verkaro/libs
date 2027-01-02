//! `docs/spec.md`, "Pinned by tests", and `specs/shared.md`'s rigs.

use super::*;
use analyze_testkit::level;
use analyze_testkit::measure::{null, peak, tone};
use analyze_testkit::rigs::{self, largest_step, loudest_above, same};
use analyze_testkit::signal::{faded, noise, sine};
use dsp_control::{FLUSH, Kind};

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

fn ch() -> Settings {
    Settings::default()
}

fn with(pairs: &[(&str, f64)]) -> Settings {
    let mut s = ch();
    for &(id, v) in pairs {
        assert!(s.set_by_id(id, v), "{id}");
    }
    s
}

fn band(id: &str) -> usize {
    Layout::CHANNEL.bands.iter().position(|d| d.id == id).unwrap()
}

#[test]
fn the_words_are_each_controls_own_and_nothing_else_differs() {
    assert_eq!(controls_in_words().len(), controls().len());
    for ((c, w), (id, words)) in controls().iter().zip(controls_in_words()).zip(CHANNEL_WORDS) {
        assert_eq!((w.id, w.long), (id, words));
        assert_eq!(format!("{:?}", Control { long: c.long, ..*w }), format!("{c:?}"));
        assert!(words.is_ascii() && words.len() > c.long.len(), "{id}");
    }
}

/// `x` through a fresh unit set to `s`, in blocks of `block`.
fn through(s: &Settings, rate: u32, x: &[f64], block: usize) -> Vec<f64> {
    let mut eq = Eq::new(rate as f64);
    eq.set(s);
    let mut y = x.to_vec();
    for b in y.chunks_mut(block) {
        eq.process(b);
    }
    y
}

/// `n` frequencies from `lo` to `hi`, evenly on a log scale, each a whole number of 5 Hz so 0.2 s
/// holds whole cycles.
fn across(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    (0..n)
        .map(|k| 5.0 * libm::round(lo * libm::pow(hi / lo, k as f64 / (n - 1) as f64) / 5.0))
        .map(|f| f.clamp(lo, hi))
        .collect()
}

/// A sine's gain through the unit, in dB: settled for 0.5 s, read over 0.2 s.
fn sine_db(s: &Settings, rate: u32, hz: f64) -> f64 {
    let (settle, len) = (rate as usize / 2, rate as usize / 5);
    let y = through(s, rate, &sine(hz, 0.5, settle + len, rate), 1024);
    20.0 * libm::log10(tone(&y, hz, rate, settle, len).0 / 0.5)
}

/// The steady gain of a constant (`nyquist` false) or of ±1 alternating (true), in dB.
fn edge_db(s: &Settings, rate: u32, nyquist: bool) -> f64 {
    let n = rate as usize;
    let x: Vec<f64> = (0..n).map(|k| if nyquist && k % 2 == 1 { -0.5 } else { 0.5 }).collect();
    let y = through(s, rate, &x, 1024);
    20.0 * libm::log10(y[n - 1000..].iter().fold(0.0f64, |m, v| m.max(v.abs())) / 0.5)
}

#[test]
fn the_controls_pass_the_check() {
    dsp_control::check(controls()).unwrap();
    dsp_control::check(controls_in_words()).unwrap();
    assert_eq!(dsp_control::check_names("eq", controls()).unwrap(), [""; 0]);
    // Every control reads and sets by its id, and only those.
    let mut s = ch();
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        assert!(s.set_by_id(c.id, c.default));
    }
    assert_eq!(s.get("lf.q"), None, "the LF has no Q to set");
    assert!(!s.set_by_id("lf.q", 2.0));
    assert!(!s.set_by_id("nope", 1.0));
}

#[test]
fn settings_are_held_to_their_ranges() {
    let mut s = ch();
    s.set_by_id("lmf.freq", 10.0);
    s.set_by_id("hf.gain", 40.0);
    s.set_by_id("hpf.slope", 7.0);
    s.set_by_id("trim", f64::NAN);
    assert_eq!(s.get("lmf.freq"), Some(200.0));
    assert_eq!(s.get("hf.gain"), Some(15.0));
    assert_eq!(s.get("hpf.slope"), Some(1.0));
    assert_eq!(s.get("trim"), Some(0.0), "not a number is the default");
    // A field set by hand is held when the unit takes it.
    let mut t = ch();
    t.bands[band("lmf")].q = 99.0;
    t.trim = -40.0;
    let mut eq = Eq::new(48_000.0);
    eq.set(&t);
    eq.process(&mut [0.0; 1024]);
    assert_eq!(eq.settings().get("lmf.q"), Some(4.0));
    assert_eq!(eq.settings().get("trim"), Some(-12.0));
}

#[test]
fn every_band_reads_its_dial() {
    for rate in RATES {
        let r = rate as f64;
        let mut worst: f64 = 0.0;
        let mut check = |what: &str, got: f64, want: f64, tol: f64| {
            worst = worst.max((got - want).abs());
            assert!((got - want).abs() < tol, "{what} at {rate}: {got} against {want}");
        };
        for g in [-15.0, -9.0, -3.0, 3.0, 9.0, 15.0] {
            // Bells at their centres: the mids, and the low and high bands switched to bells.
            for (id, lo, hi, bell) in [
                ("lmf", 200.0, 2500.0, false),
                ("hmf", 600.0, 7000.0, false),
                ("lf", 30.0, 450.0, true),
                ("hf", 1500.0, 16000.0, true),
            ] {
                for f in across(lo, hi, 5) {
                    let mut s = with(&[(&format!("{id}.freq"), f), (&format!("{id}.gain"), g)]);
                    if bell {
                        s.set_by_id(&format!("{id}.bell"), 1.0);
                    }
                    let what = format!("{id} bell {f} Hz {g} dB");
                    check(&what, response(&s, r, f), g, 0.1);
                    check(&what, sine_db(&s, rate, f), g, 0.1);
                }
            }
            // The low shelf: the dial at DC, half of it at the corner.
            for f in across(30.0, 450.0, 5) {
                let s = with(&[("lf.freq", f), ("lf.gain", g)]);
                let what = format!("lf shelf {f} Hz {g} dB");
                check(&what, response(&s, r, 1e-6), g, 0.1);
                check(&what, edge_db(&s, rate, false), g, 0.1);
                check(&what, response(&s, r, f), g / 2.0, 0.1);
                check(&what, sine_db(&s, rate, f), g / 2.0, 0.1);
            }
            // The high shelf: half the dial at the corner, where the corner is at or below an
            // eighth of the rate; at Nyquist, the analog shelf there, and the dial itself where the
            // corner is at or below a twentieth (the analog shelf is still 0.13 dB over its plateau
            // at 8 times its corner, at ±15 dB).
            for f in across(1500.0, 16000.0, 5).into_iter().filter(|&f| f <= r / 8.0) {
                let s = with(&[("hf.freq", f), ("hf.gain", g)]);
                let what = format!("hf shelf {f} Hz {g} dB");
                let nyquist = analog_high_shelf_db(f, g, r / 2.0);
                check(&what, response(&s, r, r / 2.0), nyquist, 1e-6);
                check(&what, edge_db(&s, rate, true), nyquist, 1e-6);
                if f <= r / 20.0 {
                    check(&what, edge_db(&s, rate, true), g, 0.1);
                }
                check(&what, response(&s, r, f), g / 2.0, 0.25);
                check(&what, sine_db(&s, rate, f), g / 2.0, 0.25);
            }
        }
        // The high-pass, −3 dB at its corner, both slopes.
        for slope in [0.0, 1.0] {
            for f in across(20.0, 400.0, 5) {
                let s = with(&[("hpf.in", 1.0), ("hpf.freq", f), ("hpf.slope", slope)]);
                let what = format!("hpf {f} Hz slope {slope}");
                check(&what, response(&s, r, f), -3.0103, 0.1);
                check(&what, sine_db(&s, rate, f), -3.0103, 0.1);
            }
        }
        eprintln!("{rate}: worst reading {worst:.4} dB");
    }
}

fn analog_high_shelf_db(f0: f64, g: f64, hz: f64) -> f64 {
    let a = libm::pow(10.0, g.abs() / 40.0);
    let (x, r) = (hz / f0, a.sqrt() / SHELF_Q);
    let num = (1.0 - a * x * x) * (1.0 - a * x * x) + r * r * x * x;
    let den = (a - x * x) * (a - x * x) + r * r * x * x;
    let d = 20.0 * libm::log10(a) + 10.0 * libm::log10(num / den);
    if g < 0.0 { -d } else { d }
}

fn analog_bell_db(f0: f64, q: f64, g: f64, hz: f64) -> f64 {
    let a = libm::pow(10.0, g.abs() / 40.0);
    let x = hz / f0;
    let sq = |c1: f64| (1.0 - x * x) * (1.0 - x * x) + c1 * c1 * x * x;
    let d = 10.0 * libm::log10(sq(a / q) / sq(1.0 / (a * q)));
    if g < 0.0 { -d } else { d }
}

#[test]
fn the_hf_bell_at_16_khz_keeps_its_shape() {
    let r = 44_100.0;
    for g in [-15.0, 15.0] {
        let s = with(&[("hf.freq", 16_000.0), ("hf.gain", g), ("hf.bell", 1.0)]);
        let mut worst: f64 = 0.0;
        for k in 0..=400 {
            let hz = 20.0 * libm::pow(1000.0, k as f64 / 400.0);
            worst =
                worst.max((response(&s, r, hz) - analog_bell_db(16_000.0, q_eff(BELL_Q, g), g, hz)).abs());
        }
        eprintln!("16 kHz bell at {g} dB: worst {worst:.3} dB");
        assert!(worst < 1.8, "{worst}");
    }
}

#[test]
fn flat_is_a_null() {
    let x = noise(48_000, 1.0, 3);
    for s in [
        ch(),
        with(&[("lf.in", 0.0), ("lmf.in", 0.0), ("hmf.in", 0.0), ("hf.in", 0.0)]),
        with(&[("lf.bell", 1.0), ("lmf.freq", 2000.0), ("hmf.q", 4.0), ("hf.freq", 2000.0)]),
        // Out, whatever the bands and trim say.
        with(&[("in", 0.0), ("lmf.gain", 9.0), ("hpf.in", 1.0), ("trim", 6.0)]),
    ] {
        for rate in RATES {
            let y = through(&s, rate, &x, 1024);
            assert!(x.iter().zip(&y).all(|(a, b)| a.to_bits() == b.to_bits()), "{s:?}");
        }
    }
}

#[test]
fn the_whole_is_the_product_of_its_bands() {
    let mut rng = analyze_testkit::signal::Rng::new(7);
    let mut u = || 0.5 + 0.5 * rng.uniform();
    for _ in 0..200 {
        let mut s = ch();
        for c in controls() {
            let v = match c.kind {
                Kind::Value { lo, hi, .. } => lo + (hi - lo) * u(),
                Kind::Switch { .. } => libm::round(u()),
            };
            s.set_by_id(c.id, v);
        }
        s.on = true;
        for rate in RATES {
            for k in 0..50 {
                let hz = (20.0 * libm::pow(1000.0, k as f64 / 50.0)).min(0.49 * rate as f64);
                let sum: f64 = (0..5).map(|b| band_response(&s, b, rate as f64, hz)).sum::<f64>() + s.trim;
                assert!((response(&s, rate as f64, hz) - sum).abs() < 1e-9);
            }
        }
    }
}

#[test]
fn boost_and_cut_are_inverses() {
    let x = analyze_testkit::signal::impulse(48_000, 10, 1.0);
    let pairs = |id: &str, f: f64, extra: &[(&str, f64)], g: f64| {
        let mut s = with(&[(&format!("{id}.freq"), f), (&format!("{id}.gain"), g)]);
        for &(i, v) in extra {
            s.set_by_id(i, v);
        }
        s
    };
    for rate in RATES {
        let mut cases = vec![];
        for q in [0.4, 0.7, 1.0, 2.0, 4.0] {
            cases.push(("lmf", 400.0, vec![("lmf.q", q)]));
            cases.push(("hmf", 3000.0, vec![("hmf.q", q)]));
        }
        for (id, fs) in [("lf", [30.0, 100.0, 450.0]), ("hf", [1500.0, 5000.0, 16000.0])] {
            for f in fs {
                cases.push((id, f, vec![]));
                cases.push((id, f, vec![(if id == "lf" { "lf.bell" } else { "hf.bell" }, 1.0)]));
            }
        }
        for (id, f, extra) in cases {
            let up = through(&pairs(id, f, &extra, 9.0), rate, &x, 1024);
            let back = through(&pairs(id, f, &extra, -9.0), rate, &up, 1024);
            let n = null(&x, &back);
            assert!(n < 1e-9, "{id} {f} {extra:?} at {rate}: {n:e}");
        }
    }
}

/// Where a bell's response falls to `half` (in size), searched from `from`, its centre, toward `to`.
fn half_point(s: &Settings, r: f64, half: f64, from: f64, to: f64) -> f64 {
    let (mut a, mut b) = (from, to);
    for _ in 0..80 {
        let m = (a * b).sqrt();
        if response(s, r, m).abs() > half.abs() {
            a = m;
        } else {
            b = m;
        }
    }
    (a * b).sqrt()
}

#[test]
fn a_bells_width_follows_its_gain() {
    let r = 48_000.0;
    for q in [0.5, 1.0, 4.0] {
        for g in [-15.0, -9.0, -3.0, 3.0, 9.0, 15.0] {
            let s = with(&[("lmf.freq", 1000.0), ("lmf.gain", g), ("lmf.q", q)]);
            let lo = half_point(&s, r, g / 2.0, 1000.0, 10.0);
            let hi = half_point(&s, r, g / 2.0, 1000.0, 23_000.0);
            let bw = libm::log2(hi / lo);
            let want = 2.0 * libm::asinh(1.0 / (2.0 * q_eff(q, g))) / std::f64::consts::LN_2;
            assert!((bw / want - 1.0).abs() < 0.05, "Q {q} {g} dB: {bw} octaves against {want}");
        }
    }
}

#[test]
fn the_shelf_bumps_a_little() {
    let r = 48_000.0;
    for (g, lo, hi) in [(15.0, 0.8, 1.0), (-15.0, 0.8, 1.0), (3.0, 0.18, 0.28), (-3.0, 0.18, 0.28)] {
        let s = with(&[("lf.freq", 100.0), ("lf.gain", g)]);
        let (mut top, mut bottom) = (f64::MIN, f64::MAX);
        for k in 0..=4000 {
            let v = response(&s, r, 5.0 * libm::pow(4000.0, k as f64 / 4000.0));
            (top, bottom) = (top.max(v), bottom.min(v));
        }
        // Past the plateau, and past 0 dB on the other side.
        let (over, under) = if g > 0.0 { (top - g, -bottom) } else { (g - bottom, top) };
        eprintln!("{g} dB: bump {over:.3}, dip {under:.3}");
        assert!(over > lo && over < hi, "{g}: bump {over}");
        assert!(under > lo && under < hi, "{g}: dip {under}");
    }
}

#[test]
fn the_mids_overlap() {
    for rate in RATES {
        let s = with(&[("lmf.freq", 1000.0), ("lmf.gain", 6.0), ("hmf.freq", 1000.0), ("hmf.gain", 6.0)]);
        assert!((response(&s, rate as f64, 1000.0) - 12.0).abs() < 0.1);
        assert!((sine_db(&s, rate, 1000.0) - 12.0).abs() < 0.1);
    }
}

#[test]
fn the_marker_sits_where_the_band_is_set() {
    let s = with(&[
        ("lf.gain", 6.0),
        ("lmf.gain", -4.0),
        ("hf.gain", 3.0),
        ("hf.bell", 1.0),
        ("hpf.freq", 120.0),
    ]);
    assert_eq!(marker(&s, band("hpf")), (120.0, -3.0));
    assert_eq!(marker(&s, band("lf")), (100.0, 3.0));
    assert_eq!(marker(&s, band("lmf")), (400.0, -4.0));
    assert_eq!(marker(&s, band("hf")), (10_000.0, 3.0));
}

#[test]
fn the_readouts_read_the_block() {
    let mut eq = Eq::new(48_000.0);
    eq.set(&with(&[("trim", -6.0)]));
    let mut x = sine(1000.0, 0.5, 4800, 48_000);
    eq.process(&mut x);
    let mut x = sine(1000.0, 0.5, 4800, 48_000);
    eq.process(&mut x);
    let r = eq.readouts();
    assert!((r.in_peak_db + 6.02).abs() < 0.01, "{r:?}");
    assert!((r.out_peak_db + 12.02).abs() < 0.01, "{r:?}");
    assert_eq!(r.gr_db, 0.0);
    eq.process(&mut []);
    assert_eq!(eq.readouts().in_peak_db, -300.0);
}

// --- The rigs (`specs/shared.md`, "The test rigs every unit uses").

impl rigs::Unit for Eq {
    fn process(&mut self, x: &mut [f64]) {
        Eq::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Eq::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        self.readouts().gr_db
    }
}

/// `specs/shared.md`'s held key, `id` moved from `base`, with more than a second after it: by then the
/// output is a fresh unit's, set to the last setting.
fn held_key(rate: u32, base: Settings, id: &str, path: &[f64]) {
    let r = rate as usize;
    let total = rigs::held_key_len(rate) + 3 * r / 4;
    let x = faded(sine(rigs::HELD_HZ, level(-12.0), total, rate), r / 50);
    let set = |v: f64| {
        let mut s = base;
        s.set_by_id(id, v);
        s
    };
    let last = std::cell::Cell::new(base);
    let held = rigs::held_key_on(
        &x,
        4000.0,
        || Eq::new(rate as f64),
        |eq, v| eq.set(&set(v)),
        |eq, v| {
            assert!(eq.settled(), "{id}: settled 50 ms after");
            assert_eq!(eq.settings(), set(v).held(), "{id}: the last setting holds");
            last.set(set(v));
        },
        rate,
        path,
        id,
    );
    assert!(held.burst < -80.0, "{id} at {rate}: {:.1} dB above 4 kHz", held.burst);
    // A fresh unit set to the last setting, a second on: the same within 1e-6.
    let fresh = through(&last.get(), rate, &x, 1024);
    let tail = total - r / 4;
    let n = null(&held.out[tail..], &fresh[tail..]);
    assert!(n < 1e-6, "{id} at {rate}: {n:e} from a fresh unit");
    eprintln!(
        "{id} at {rate}: step {:.3} of the bound, {:.1} dB above 4 kHz, {n:.1e} off",
        held.step / held.bound,
        held.burst
    );
}

#[test]
fn a_held_key_glides() {
    for rate in RATES {
        // The low-mid cut, so the sweep's loudest is at its ends.
        held_key(rate, with(&[("lmf.gain", -12.0)]), "lmf.freq", &rigs::grid(controls(), "lmf.freq"));
        held_key(rate, ch(), "hf.gain", &rigs::grid(controls(), "hf.gain"));
        held_key(rate, with(&[("hpf.in", 1.0)]), "hpf.freq", &rigs::grid(controls(), "hpf.freq"));
        held_key(rate, with(&[("lf.freq", 450.0), ("lf.gain", 15.0)]), "lf.bell", &[0.0, 1.0]);
    }
}

#[test]
fn a_step_crossfades_to_the_new_set() {
    for rate in RATES {
        let r = rate as usize;
        let n = 2 * r;
        let x = faded(sine(1000.0, level(-12.0), n, rate), r / 50);
        let at = 12 * 1024;
        let up = with(&[("lmf.gain", 12.0)]);
        let mut eq = Eq::new(rate as f64);
        let mut y = x.clone();
        eq.process(&mut y[..at]);
        eq.set(&up);
        eq.process(&mut y[at..]);
        let from = r / 10;
        let bound = 1.1
            * largest_step(&through(&ch(), rate, &x, 1024), from)
                .max(largest_step(&through(&up, rate, &x, 1024), from));
        assert!(largest_step(&y, from) <= bound, "{rate}: a step");
        let burst = loudest_above(&y, from, rate, 4000.0);
        assert!(burst < -80.0, "{rate}: {burst:.1} dB above 4 kHz");
        // From 200 ms after the step, the new set's steady output.
        let settled = at + r / 5;
        let new = through(&up, rate, &x, 1024);
        let d = null(&y[settled..], &new[settled..]);
        assert!(d < 1e-9, "{rate}: {d:e}");
    }
}

/// A 40 Hz sine at −6 dBFS through the LF shelf at 30 Hz, stepped from `g0` to `g1` dB: the loudest
/// bin above 4 kHz, the largest the output strays from the old and new sets' steady outputs
/// crossfaded, and its peak after the step against theirs.
fn shelf_step(rate: u32, g0: f64, g1: f64, from_rest: bool) -> (f64, f64, f64) {
    let r = rate as usize;
    let x = faded(sine(40.0, 0.5, r, rate), r / 50);
    let (old, new) =
        (with(&[("lf.freq", 30.0), ("lf.gain", g0)]), with(&[("lf.freq", 30.0), ("lf.gain", g1)]));
    let at = 12 * 1024;
    let mut eq = Eq::new(rate as f64);
    eq.from_rest = from_rest;
    eq.set(&old);
    let mut y = x.clone();
    eq.process(&mut y[..at]);
    eq.set(&new);
    eq.process(&mut y[at..]);
    let (a, b) = (through(&old, rate, &x, 1024), through(&new, rate, &x, 1024));
    let fade = libm::round(0.01 * rate as f64) as usize;
    let ideal: Vec<f64> = (0..r)
        .map(|k| {
            let t = if k < at { 0.0 } else { ((k - at + 1) as f64 / fade as f64).min(1.0) };
            (1.0 - t) * a[k] + t * b[k]
        })
        .collect();
    let steady = peak(&a[at..]).max(peak(&b[at..]));
    (loudest_above(&y, r / 10, rate, 4000.0), null(&y, &ideal), peak(&y[at..]) / steady)
}

#[test]
fn the_new_set_starts_settled() {
    for rate in RATES {
        for g1 in [6.0, 15.0] {
            let (burst, off, over) = shelf_step(rate, 0.0, g1, false);
            let (_, off_rest, over_rest) = shelf_step(rate, 0.0, g1, true);
            eprintln!(
                "{rate}, 0 to {g1} dB: {burst:.1} dB above 4 kHz, {off:.4} off, peak {over:.4} of steady; from rest {off_rest:.4} off, peak {over_rest:.3}"
            );
            assert!(burst < -80.0, "{rate}: {burst:.1} dB above 4 kHz");
            assert!(off < 0.005, "{rate}, 0 to {g1}: {off} off the steady crossfade");
            assert!(over < 1.005, "{rate}, 0 to {g1}: peak {over} of steady");
            // Without the pre-roll it thumps: what the test is for.
            assert!(
                off_rest > 0.03 && over_rest > 1.05,
                "{rate}, 0 to {g1}: from rest {off_rest}, {over_rest}"
            );
        }
    }
}

/// A stream of settings at multiples of 1,024 samples, the trim and In among them.
fn stream() -> Vec<(usize, Settings)> {
    vec![
        (0, with(&[("hpf.in", 1.0), ("lf.gain", 6.0), ("lmf.gain", -9.0), ("lmf.q", 3.0), ("hf.gain", 4.0)])),
        (
            4 * 1024,
            with(&[("hpf.in", 1.0), ("hpf.slope", 0.0), ("lf.bell", 1.0), ("lf.gain", -6.0), ("trim", 4.0)]),
        ),
        (5 * 1024, with(&[("hmf.gain", 12.0), ("hmf.freq", 6000.0), ("trim", -3.0)])),
        (9 * 1024, with(&[("in", 0.0), ("hmf.gain", 12.0)])),
        (12 * 1024, with(&[("hf.bell", 1.0), ("hf.gain", -15.0), ("hf.freq", 16000.0)])),
        (13 * 1024, with(&[("hf.bell", 1.0), ("hf.gain", 15.0), ("hf.freq", 16000.0), ("lmf.gain", 3.0)])),
    ]
}

/// The stream's setting for the block at `at`, if one lands there.
fn streamed(eq: &mut Eq, at: usize) {
    if let Some((_, set)) = stream().iter().find(|(k, _)| *k == at) {
        eq.set(set);
    }
}

fn run_stream(rate: u32, l: &[f64], r: &[f64], block: usize, two: bool) -> (Vec<f64>, Vec<f64>) {
    let mut eq = Eq::new(rate as f64);
    let (mut a, mut b) = (l.to_vec(), r.to_vec());
    let mut at = 0;
    while at < a.len() {
        streamed(&mut eq, at);
        let end = (at + block).min(a.len());
        if two {
            eq.process2(&mut a[at..end], &mut b[at..end]);
        } else {
            eq.process(&mut a[at..end]);
        }
        at = end;
    }
    (a, b)
}

#[test]
fn the_same_bits_at_any_block_size_and_twice() {
    for rate in RATES {
        let n = 16 * 1024;
        let (l, r) = (noise(n, 0.5, 1), sine(300.0, 0.5, n, rate));
        rigs::blocks(|| Eq::new(rate as f64), streamed, &l, &r);
        let (a, b) = run_stream(rate, &l, &r, 1024, true);
        let (m, _) = run_stream(rate, &l, &r, 1024, false);
        assert!(same(&a, &m), "{rate}: one channel is the left of two");
        // The right channel is the left's filters on its own input.
        let (rr, _) = run_stream(rate, &r, &l, 64, false);
        assert!(same(&b, &rr), "{rate}: the right channel alone");
        assert!(null(&a, &l) > 0.01, "the stream did something");
    }
}

#[test]
fn every_output_is_finite() {
    let rate = 48_000;
    for (name, x) in rigs::trials(rate) {
        let (y, _) = run_stream(rate, &x, &x, 256, true);
        assert!(y.iter().all(|v| v.is_finite()), "{name}");
    }
}

#[test]
fn a_tail_to_silence_takes_no_longer() {
    let rate = 48_000;
    // Bands whose memory falls past the denormals within the ten seconds, unflushed.
    let s = with(&[
        ("hpf.in", 1.0),
        ("hpf.freq", 400.0),
        ("lf.freq", 450.0),
        ("lf.gain", 15.0),
        ("lmf.freq", 1000.0),
        ("lmf.gain", 9.0),
        ("hmf.gain", -9.0),
        ("hf.gain", 6.0),
    ]);
    let mut eq = Eq::new(rate as f64);
    eq.set(&s);
    // A second of noise, then ten falling past −300 dBFS to silence.
    rigs::tail(&mut eq, &noise(rate as usize, 1.0, 9), rate);
    let mem = eq.mem[eq.live][0].sec;
    assert!(
        mem.iter().flatten().flatten().all(|&v| v == 0.0 || v.abs() >= FLUSH),
        "no state below the flush"
    );
    assert!(mem.iter().flatten().flatten().all(|&v| v == 0.0), "fallen to 0");
}

#[test]
fn out_is_the_input_to_the_bit() {
    for rate in RATES {
        let n = rate as usize;
        let x = noise(n, 0.7, 5);
        let busy = with(&[("hpf.in", 1.0), ("lf.gain", 6.0), ("hmf.gain", -9.0), ("trim", 5.0)]);
        let mut eq = Eq::new(rate as f64);
        eq.set(&busy);
        let mut y = x.clone();
        eq.process(&mut y[..n / 2]);
        eq.set(&Settings { on: false, ..busy });
        eq.process(&mut y[n / 2..]);
        // 10 ms for the crossfade, 5 for the trim: out from there on.
        let from = n / 2 + n / 50;
        assert!(same(&x[from..], &y[from..]), "{rate}");
    }
}

// --- Measured from outside, by assay's engine (its milestone 1, session C, 2026-12-22): played and
// read as any process is, and held to `docs/spec.md`'s figures.

fn measured(rate: u32, name: &str, s: &Settings, checks: &str) -> analyze_probe::Report {
    let text = format!("schema = 1\nname = \"{name}\"\nrate = {rate}\n{checks}");
    let plan = analyze_probe::Plan::from_toml(&text).unwrap();
    let report = analyze_probe::run(&plan, || {
        let mut eq = Eq::new(rate as f64);
        eq.set(s);
        eq
    });
    report.outcomes.iter().for_each(|o| eprintln!("{name} at {rate}: {}", o.line()));
    report
}

/// Every band at work: the curve by an impulse and by tones is the curve that's drawn; it's linear,
/// steady, not late and clean; and a held key glides.
#[test]
fn assay_reads_the_curve_thats_drawn() {
    for rate in RATES {
        let s = with(&[
            ("hpf.in", 1.0),
            ("lf.gain", 6.0),
            ("lmf.gain", -4.5),
            ("hmf.gain", 3.0),
            ("hmf.q", 2.0),
            ("hf.gain", 9.0),
            ("trim", -2.0),
        ]);
        let drawn: String = [30.0, 80.0, 100.0, 250.0, 400.0, 1000.0, 3000.0, 10_000.0, 16_000.0, 20_000.0]
            .iter()
            .map(|hz| format!("[{hz}, {}],", response(&s, rate as f64, *hz)))
            .collect();
        let checks = format!(
            r#"
            [[check]]
            measure = "response"
            method = "impulse"
            expect = {{ curve = [{drawn}], tol = 0.01 }}
            [[check]]
            measure = "response"
            method = "stepped"
            expect = {{ curve = [{drawn}], tol = 0.01 }}
            [[check]]
            measure = "linear"
            expect = {{ holds = true }}
            [[check]]
            measure = "time_invariant"
            expect = {{ holds = true }}
            [[check]]
            measure = "deterministic"
            expect = {{ holds = true }}
            [[check]]
            measure = "finite"
            expect = {{ holds = true }}
            [[check]]
            measure = "blocks"
            expect = {{ holds = true }}
            [[check]]
            measure = "latency"
            expect = {{ value = 0, tol = 0 }}
            [[check]]
            measure = "thd_n"
            at_dbfs = -6
            expect = {{ max = -150 }}
            [[check]]
            measure = "clicks"
            expect = {{ max = 0 }}
            "#
        );
        let mut r = measured(rate, "every band in", &s, &checks);
        let x = faded(sine(rigs::HELD_HZ, level(-12.0), rigs::held_key_len(rate), rate), rate as usize / 50);
        let gain = |v: f64| Settings { trim: s.trim, ..with(&[("hf.gain", v)]) };
        let make = || {
            let mut eq = Eq::new(rate as f64);
            eq.set(&gain(0.0));
            eq
        };
        let path = rigs::grid(controls(), "hf.gain");
        let held = rigs::try_held_key(&x, 4000.0, make, |u, v| u.set(&gain(v)), |_, _| {}, rate, &path, &[]);
        r.rig("held key, hf.gain", held.check());
        r.must_pass();
    }
}

/// `docs/spec.md`, "Readings": the dial at a bell's centre and far down a low shelf, half of it at a
/// shelf's corner, −3 dB at the high-pass's.
#[test]
fn assay_reads_each_band_at_its_dial() {
    type Dial<'a> = (&'a str, &'a [(&'a str, f64)], &'a str);
    let dials: [Dial; 6] = [
        ("the high-pass", &[("hpf.in", 1.0), ("hpf.freq", 80.0)], "[80, -3.0103]"),
        ("the low shelf", &[("lf.freq", 100.0), ("lf.gain", 9.0)], "[1, 9], [100, 4.5]"),
        ("the low-mid", &[("lmf.freq", 400.0), ("lmf.gain", -12.0)], "[400, -12]"),
        ("the high-mid", &[("hmf.freq", 3000.0), ("hmf.gain", 15.0), ("hmf.q", 4.0)], "[3000, 15]"),
        ("the high shelf", &[("hf.freq", 5000.0), ("hf.gain", -9.0)], "[5000, -4.5, 0.25]"),
        (
            "both mids on 1 kHz",
            &[("lmf.freq", 1000.0), ("lmf.gain", 6.0), ("hmf.freq", 1000.0), ("hmf.gain", 6.0)],
            "[1000, 12]",
        ),
    ];
    for (name, set, points) in dials {
        let check =
            format!("[[check]]\nmeasure = \"response\"\nexpect = {{ curve = [{points}], tol = 0.1 }}\n");
        measured(48_000, name, &with(set), &check).must_pass();
    }
}

/// assay's `eq` pack on a curve with every band in, and on the same EQ broken on purpose: each fault fails,
/// and the check that fails is the one that's for it.
#[test]
fn the_pack_passes_and_a_broken_one_is_named() {
    use rigs::{Broken, Fault};
    let s = with(&[("hpf.in", 1.0), ("lf.gain", 6.0), ("lmf.gain", -4.5), ("hf.gain", 9.0)]);
    let drawn: String = [30.0, 100.0, 1000.0, 10_000.0, 20_000.0]
        .iter()
        .map(|hz| format!("[{hz}, {}],", response(&s, 48_000.0, *hz)))
        .collect();
    let text =
        format!("schema = 1\nname = \"the EQ\"\nrate = 48000\npack = \"eq\"\n[stated]\ncurve = [{drawn}]\n");
    let plan = analyze_probe::Plan::from_toml(&text).unwrap();
    let made = |s: &Settings| {
        let mut eq = Eq::new(48_000.0);
        eq.set(s);
        eq
    };
    analyze_probe::run(&plan, || made(&s)).must_pass();
    for (fault, by) in [
        (Fault::Click, "clicks"),
        (Fault::Zipper, "blocks"),
        (Fault::Quiet, "finite"),
        (Fault::Dc, "dc"),
        (Fault::Folds, "linear"),
    ] {
        let report = analyze_probe::run(&plan, || Broken::new(made(&s), fault));
        let found = report.not_passed();
        assert!(found.contains(&by), "{fault:?} fails {found:?}, and not {by}");
    }
    // A band a tenth of a dB out.
    let off = Settings { trim: s.trim + 0.1, ..s };
    assert_eq!(analyze_probe::run(&plan, || made(&off)).not_passed(), ["response"]);
}

/// Every band at its ends, one at a time and all together, held to what it says of itself.
#[test]
fn its_facts_hold() {
    let all = |g: f64, bell: f64| {
        with(&[
            ("hpf.in", 1.0),
            ("lf.gain", g),
            ("lf.bell", bell),
            ("lmf.gain", g),
            ("hmf.gain", g),
            ("hf.gain", g),
            ("hf.bell", bell),
        ])
    };
    let mut sets = vec![all(15.0, 0.0), all(-15.0, 0.0), all(15.0, 1.0), all(-15.0, 1.0), all(2.0, 0.0)];
    for d in Layout::CHANNEL.bands.iter().filter(|d| d.kind != HighPass) {
        let id = |c: &str| format!("{}.{c}", d.id);
        let find = |c: &str| dsp_control::find(controls(), &id(c)).copied();
        let Some(Kind::Value { lo, hi, .. }) = find("freq").map(|c| c.kind) else { panic!("{}", d.id) };
        for f in [lo, (lo * hi).sqrt(), hi] {
            for g in [-15.0, -4.0, 4.0, 15.0] {
                let mut s = with(&[(&id("freq"), f), (&id("gain"), g)]);
                for q in find("q").map_or(vec![], |c| vec![c.clamp(0.0), c.clamp(100.0)]) {
                    s.set_by_id(&id("q"), q);
                    sets.push(s);
                }
                sets.push(s);
            }
        }
    }
    // Every set at one rate, and the first few, all the bands at once, at the others.
    for rate in RATES {
        let few = if rate == 48_000 { sets.len() } else { 5 };
        for s in &sets[..few] {
            let make = || {
                let mut eq = Eq::new(rate as f64);
                eq.set(s);
                eq
            };
            analyze_probe::facts_hold(make, rate).unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
        }
    }
}

#[test]
fn out_or_flat_it_is_let_through() {
    let facts = |s: &Settings| {
        let mut eq = Eq::new(48_000.0);
        eq.set(s);
        eq.facts()
    };
    assert_eq!(facts(&ch()), Facts::THROUGH);
    assert_eq!(facts(&with(&[("in", 0.0), ("lf.gain", 9.0)])), Facts::THROUGH);
    // A gentle slope passes the mark, and a steep bell in the middle of it doesn't.
    assert_eq!(facts(&with(&[("hf.gain", 4.0)])).mark, Mark::Passes);
    assert_eq!(facts(&with(&[("hmf.gain", 15.0), ("hmf.freq", 4000.0), ("hmf.q", 3.0)])).mark, Mark::Off);
}
