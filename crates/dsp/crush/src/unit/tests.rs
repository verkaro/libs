//! Crush's checks (`BRIEF-futz-crush.md`, section 7), by hand until assay runs them (step C4).

use super::*;
use analyze_testkit::corpus::speech;
use analyze_testkit::measure::{dc, harmonics, null, peak, products, rms, spectrum, thd_n, tone};
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::{ccif, noise, sine, smpte, twin};
use analyze_testkit::{db, level};
use std::f64::consts::PI;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];
/// The quantizer's tone, at the peak the brief's figures were worked at.
const HZ: f64 = 997.0;
const HALF: f64 = 0.5;

impl rigs::Unit for Crush {
    fn process(&mut self, x: &mut [f64]) {
        Crush::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Crush::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        self.readouts().gr_db
    }
}

/// The rounding alone.
fn rounded(law: Law, bits: u32, dither: bool) -> Settings {
    Settings { hold: false, law: Some(law), bits, dither, ..Settings::default() }
}

/// The hold alone.
fn held(hz: f64) -> Settings {
    Settings { rate: hz, law: None, ..Settings::default() }
}

/// Neither: the round trip.
fn neither() -> Settings {
    Settings { hold: false, law: None, ..Settings::default() }
}

fn unit(rate: u32, s: &Settings) -> Crush {
    let mut u = Crush::new(f64::from(rate));
    u.set(s);
    u
}

fn run(mut u: Crush, x: &[f64]) -> Vec<f64> {
    let mut y = x.to_vec();
    y.chunks_mut(1024).for_each(|c| u.process(c));
    y
}

fn through(rate: u32, s: &Settings, x: &[f64]) -> Vec<f64> {
    run(unit(rate, s), x)
}

/// A second of a sine through the unit, once it has run a second.
fn settled(rate: u32, s: &Settings, hz: f64, amp: f64) -> Vec<f64> {
    let n = rate as usize;
    through(rate, s, &sine(hz, amp, 2 * n, rate)).split_off(n)
}

fn voice(rate: u32) -> Vec<f64> {
    speech(110.0, 1.0, 1.0, 0.2, rate, 5)
}

/// Three tenths of a second of it.
fn word(rate: u32) -> Vec<f64> {
    speech(110.0, 1.0, 0.3, 0.2, rate, 5)
}

/// Four times the rate, by `twice` run a block at a time.
fn up(x: &[f64]) -> Vec<f64> {
    let mut u = x.to_vec();
    for _ in 0..2 {
        let mut over = vec![0.0; 2 * u.len()];
        Up::new().run(&u, &mut over);
        u = over;
    }
    u
}

fn down(x: &[f64]) -> Vec<f64> {
    let mut u = x.to_vec();
    for _ in 0..2 {
        let mut under = vec![0.0; u.len() / 2];
        Down::new().run(&u, &mut under);
        u = under;
    }
    u
}

fn dither(s: &Settings, k: usize) -> f64 {
    if s.dither { quantize::dither(0, 0, k as u64) } else { 0.0 }
}

fn round(s: &Settings, v: f64, k: usize) -> f64 {
    s.law.map_or(v, |law| quantize::quantize(law, s.bits, v, dither(s, k)))
}

/// What the held staircase should be at 4×, written out plainly: every value's instant from its number,
/// the value read there, rounded, and its edge put between samples; a sample late, as the unit has it.
fn staircase(x: &[f64], rate: u32, s: &Settings) -> Vec<f64> {
    let u = up(x);
    let fast = f64::from(4 * rate);
    let mut y = vec![0.0; u.len() + 1];
    let (mut old, mut was) = (0.0, None);
    for i in 0..u.len() {
        let place = Place::default().after(i as u64, s.rate, fast);
        if was != Some(place.k) {
            let ago = place.ago(s.rate);
            let before = if i == 0 { 0.0 } else { u[i - 1] };
            let new = round(s, hold::value(before, u[i], ago), place.k as usize);
            let (left, at) = hold::edge(new - old, ago);
            y[i] += left;
            y[i + 1] += at;
            old = new;
        }
        y[i + 1] += old;
        was = Some(place.k);
    }
    y.truncate(u.len());
    y
}

/// The unit written out plainly.
fn method(x: &[f64], rate: u32, s: &Settings) -> Vec<f64> {
    if s.hold {
        return down(&staircase(x, rate, s));
    }
    down(&up(x)).iter().enumerate().map(|(k, v)| round(s, *v, k)).collect()
}

const LAWS: [Law; 3] = [Law::Linear, Law::Mu, Law::A];

/// Both halves in every law, dithered and not, and each alone.
fn every_way() -> Vec<Settings> {
    let mut all = vec![neither(), held(8000.0), held(1234.5)];
    for law in LAWS {
        for dither in [false, true] {
            all.push(rounded(law, 6, dither));
            all.push(Settings { hold: true, ..rounded(law, 6, dither) });
        }
    }
    all
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("crush", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    assert_eq!((s.on, s.hold, s.rate, s.law), (true, true, 8000.0, Some(Law::Linear)));
    assert_eq!((s.bits, s.dither, s.output, s.mix), (8, false, 0.0, 100.0));
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        assert!(s.set_by_id(c.id, c.default));
    }
    assert!(!s.set_by_id("tone", 1.0) && s.get("tone").is_none());
    let find = |id| dsp_control::find(controls(), id).unwrap();
    // As typed at a panel, and as a recipe has them.
    assert_eq!(find("rate").parse("11.025k"), Some(11_025.0));
    assert_eq!(find("rate").read("rate", "11.025 kHz"), Ok(11_025.0));
    assert_eq!((find("law").parse("mu"), find("law").parse("a")), (Some(2.0), Some(3.0)));
    assert_eq!(find("law").read("law", "mu-law"), Ok(2.0));
    for (i, law) in [None, Some(Law::Linear), Some(Law::Mu), Some(Law::A)].into_iter().enumerate() {
        assert!(s.set_by_id("law", i as f64) && s.law == law && s.get("law") == Some(i as f64));
    }
    assert!(s.set_by_id("bits", 7.6) && s.bits == 8);
    let t = Settings { rate: 99.0, bits: 99, output: -99.0, mix: f64::NAN, ..s }.held();
    assert_eq!((t.rate, t.bits, t.output, t.mix), (250.0, 16, -24.0, 100.0));
}

#[test]
fn out_is_the_input_to_the_bit() {
    let x = voice(48_000);
    let s = Settings { on: false, output: 24.0, bits: 1, ..Settings::default() };
    assert!(same(&x, &through(48_000, &s, &x)));
}

#[test]
fn mix_0_and_both_off_are_the_round_trip_to_the_bit() {
    let x = voice(48_000);
    let trip = down(&up(&x));
    assert!(same(&through(48_000, &neither(), &x), &trip));
    for s in every_way() {
        assert!(same(&through(48_000, &Settings { mix: 0.0, ..s }, &x), &trip), "{s:?}");
    }
}

#[test]
fn the_unit_is_its_method_to_the_bit() {
    for rate in RATES {
        let x = voice(rate);
        for s in every_way() {
            assert!(same(&through(rate, &s, &x), &method(&x, rate, &s)), "{rate}: {s:?}");
        }
    }
}

// The rounding, the hold off.

/// Everything but the tone, against a full-scale sine, dB.
fn residual(s: &Settings) -> f64 {
    let (rate, n) = (48_000, 48_000);
    let y = settled(rate, s, HZ, HALF);
    db(thd_n(&y, HZ, rate, 0, n) * tone(&y, HZ, rate, 0, n).0)
}

#[test]
fn the_errors_level_is_the_formulas() {
    for bits in [2, 4, 5, 6, 7, 8, 10, 12, 14, 16] {
        let b = f64::from(bits);
        let (hiss, grit) =
            (residual(&rounded(Law::Linear, bits, true)), residual(&rounded(Law::Linear, bits, false)));
        let (a, g) = (hiss + (6.02 * b - 3.01), grit + (6.02 * b + 1.76));
        println!(
            "{bits} bits: dithered {hiss:.2} ({a:+.2} from the formula), undithered {grit:.2} ({g:+.2})"
        );
        assert!(a.abs() < 0.1 || bits < 4, "{bits} bits, dithered: {hiss}");
        assert!(g.abs() < 0.3 || bits < 6, "{bits} bits, undithered: {grit}");
    }
}

#[test]
fn every_sample_is_on_the_grid() {
    let x = voice(48_000);
    for bits in 1..=16 {
        let steps = quantize::steps(bits);
        for dither in [false, true] {
            for v in through(48_000, &rounded(Law::Linear, bits, dither), &x) {
                let k = v * steps;
                assert!(k == k.round() && k.abs() <= steps, "{bits} bits: {v}");
            }
        }
    }
}

#[test]
fn silence_is_silent_or_three_levels() {
    let rate = 48_000;
    let x = vec![0.0; 10 * rate as usize];
    for law in LAWS {
        for hold in [false, true] {
            let s = Settings { hold, ..rounded(law, 8, false) };
            assert!(through(rate, &s, &x).iter().all(|v| *v == 0.0), "{s:?}");
        }
    }
    let y = through(rate, &rounded(Law::Linear, 8, true), &x);
    let q = 1.0 / quantize::steps(8);
    assert!(y.iter().all(|v| [-q, 0.0, q].contains(v)) && y.contains(&q) && y.contains(&-q));
    assert!(dc(&y).abs() <= q / 100.0, "{} of a step", dc(&y) / q);
}

#[test]
fn undithered_there_are_no_even_harmonics() {
    let rate = 48_000;
    for law in LAWS {
        for amp in [level(-40.0), HALF] {
            let y = settled(rate, &rounded(law, 8, false), 1000.0, amp);
            let h = harmonics(&y, 1000.0, rate, 0, y.len(), usize::MAX);
            let worst = h.iter().skip(1).step_by(2).map(|e| db(e.0 / h[0].0)).fold(-300.0, f64::max);
            println!("{law:?} at {:.0}: the worst even harmonic {worst:.1} dB", db(amp));
            assert!(worst <= -120.0, "{law:?}: {worst}");
        }
    }
}

#[test]
fn past_full_scale_it_clips_and_says_so() {
    let rate = 48_000;
    let x = sine(HZ, level(6.0), rate as usize, rate);
    for law in LAWS {
        let mut u = unit(rate, &rounded(law, 8, false));
        let mut y = x.clone();
        u.process(&mut y);
        assert_eq!(peak(&y), 1.0, "{law:?}");
        // Past 1 in 2 sin: two thirds of the time.
        let clipped = u.readouts().clipped;
        assert!((clipped - 2.0 / 3.0).abs() < 0.01, "{law:?}: {clipped}");
        let mut u = unit(rate, &Settings { hold: true, ..rounded(law, 8, false) });
        u.process(&mut x.clone());
        assert!((u.readouts().clipped - 2.0 / 3.0).abs() < 0.01, "{law:?}, held");
    }
}

/// The tone against everything else, dB, 8 bits.
fn snr(law: Law, bits: u32, dbfs: f64) -> f64 {
    -db(thd_n(&settled(48_000, &rounded(law, bits, false), HZ, level(dbfs)), HZ, 48_000, 0, 48_000))
}

/// Flat at −10, −20 and −30 dBFS, where the brief's model read it. Between those the error ripples as the
/// tone's peak goes from one level to the next, up to 2 dB (measured 2026-12-24, every half dB).
#[test]
fn the_phone_laws_keep_a_quiet_voice() {
    for (law, formula, tol, between) in [(Law::Mu, 38.05, 1.5, 1.7), (Law::A, 38.17, 1.0, 1.0)] {
        let span = |at: &[f64]| at.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)));
        let at = [-10.0, -20.0, -30.0].map(|d| snr(law, 8, d));
        assert!((at[1] - formula).abs() < tol, "{law:?}: {}", at[1]);
        let (lo, hi) = span(&at);
        assert!(hi - lo < 1.0, "{law:?}: {lo} to {hi}");
        let every: Vec<f64> = (0..=40).map(|k| snr(law, 8, -10.0 - 0.5 * f64::from(k))).collect();
        let (lo, hi) = span(&every);
        println!(
            "{law:?}, 8 bits: {at:.2?} dB, the formula {formula}; every half dB between, {lo:.2} to {hi:.2}"
        );
        assert!(formula - lo < between && hi - formula < between, "{law:?}: {lo} to {hi}");
    }
}

// The hold, the law off.

/// `sinc(g / R)`, dB.
fn sinc(g: f64, hz: f64) -> f64 {
    let x = PI * g / hz;
    db((libm::sin(x) / x).abs())
}

/// A tone at −6 dBFS held at `hz`: the levels under 20 kHz, dBFS, a hertz a bin.
fn lines(rate: u32, hz: u32, f: u32) -> Vec<f64> {
    let y = settled(rate, &held(f64::from(hz)), f64::from(f), HALF);
    spectrum(&y)[..=20_000].iter().map(|a| db(*a)).collect()
}

/// The loudest line under 20 kHz that isn't the tone's, an image or an alias, `m·hz ± f`: dBFS, Hz.
fn off_lines(lines: &[f64], hz: u32, f: u32) -> (f64, usize) {
    let own = |k: usize| {
        let past = k as u32 % hz;
        past == f % hz || past == (hz - f % hz) % hz
    };
    let worst =
        (20..lines.len()).filter(|k| !own(*k)).max_by(|a, b| lines[*a].total_cmp(&lines[*b])).unwrap();
    (lines[worst], worst)
}

#[test]
fn a_held_tone_and_its_images_are_the_formulas() {
    let amp = db(HALF);
    for (rate, hz, first) in [
        (44_100, 8000, 0.1),
        (48_000, 8000, 0.1),
        (96_000, 8000, 0.1),
        (44_100, 11_025, 0.15),
        (48_000, 11_025, 0.15),
    ] {
        let got = lines(rate, hz, 1000);
        let loss = got[1000] - amp;
        let off = loss - sinc(1000.0, f64::from(hz));
        println!("{rate}, held at {hz}: the tone {loss:.3} dB, {off:+.4} from the formula");
        assert!(off.abs() < 0.02, "{rate}, {hz}: {loss}");
        for (m, tol) in [(1, first), (2, 0.4)] {
            for g in [m * hz - 1000, m * hz + 1000].into_iter().filter(|g| *g <= 20_000) {
                let want = sinc(f64::from(g), f64::from(hz)) - sinc(1000.0, f64::from(hz));
                let is = got[g as usize] - got[1000];
                println!("  {g} Hz: {is:.2} dB under the tone, {:+.3} from the formula", is - want);
                assert!((is - want).abs() < tol, "{rate}, {hz}, {g} Hz: {is} against {want}");
            }
        }
    }
}

#[test]
fn the_rate_reads_from_the_images() {
    for (rate, hz) in [(48_000, 8000), (44_100, 8000), (48_000, 7001), (96_000, 11_025)] {
        let got = lines(rate, hz, 1000);
        // The two loudest over the tone, either side of the rate.
        let near = |lo: u32, hi: u32| {
            (lo as usize..(hi as usize).min(got.len())).max_by(|a, b| got[*a].total_cmp(&got[*b])).unwrap()
                as u32
        };
        assert!(near(1500, hz).abs_diff(hz - 1000) <= 1, "{rate}, {hz}: {}", near(1500, hz));
        assert!(near(hz, 2 * hz - 2000).abs_diff(hz + 1000) <= 1, "{rate}, {hz}");
    }
}

#[test]
fn a_tone_over_half_the_rate_comes_back_as_its_alias() {
    for rate in RATES {
        let alias = lines(rate, 8000, 5000)[3000] - db(HALF);
        println!("{rate}: 5 kHz held at 8 kHz, a line at 3 kHz at {alias:.3} dB");
        assert!((alias - sinc(3000.0, 8000.0)).abs() < 0.1, "{rate}: {alias}");
    }
}

/// A rate that divides the host's has nothing else in it at all. One that doesn't has the host's grid
/// showing by what's lost reading a value on a straight line, so it rises with the tone: each `most` is 3 dB over
/// the worst of ten hold rates from 500 Hz to 20 kHz, at 44.1 kHz (2026-12-24). The brief's ceiling is
/// −80 dBFS for 1 kHz.
#[test]
fn nothing_of_the_hosts_rate_shows_through() {
    for (rate, hz, f, most) in [
        (48_000, 8000, 1000, -200.0),
        (96_000, 8000, 1000, -200.0),
        (44_100, 11_025, 1000, -200.0),
        (48_000, 16_000, 15_000, -200.0),
        (44_100, 8000, 1000, -84.0),
        (44_100, 6000, 1000, -84.0),
        (48_000, 11_025, 1000, -84.0),
        (96_000, 11_025, 1000, -84.0),
        (44_100, 500, 2000, -75.9),
        (44_100, 500, 5000, -62.2),
        (44_100, 2000, 10_000, -47.1),
        (44_100, 6000, 15_000, -40.9),
    ] {
        let (worst, at) = off_lines(&lines(rate, hz, f), hz, f);
        println!("{rate}, held at {hz}, a tone at {f}: the loudest other line {worst:.1} dBFS, at {at} Hz");
        assert!(worst <= most, "{rate}, {hz}, {f}: {worst} at {at}");
    }
}

/// Against the dry trip's peak, as Drive's is: the trip's phase alone lifts noise's by 7 dB. The edges
/// ring in the way down, by up to 0.97 dB (2026-12-24; the brief's 0.13 was of a tone whose values fell at
/// the same eight places each time round). The RMS is of every 50 ms, lined up by the latency and half
/// the hold, but noise's of the whole: 400 values of it in 50 ms are up to 0.5 dB out by chance.
#[test]
fn it_is_never_much_louder() {
    for rate in RATES {
        let n = 2 * rate as usize;
        for (name, x) in [
            ("a sine", sine(HZ, level(-1.0), n, rate)),
            ("speech", speech(110.0, 1.0, 2.0, 0.2, rate, 3)),
            ("noise", noise(n, level(-12.0), 4)),
        ] {
            let trip = peak(&down(&up(&x)));
            for law in [None, Some(Law::Linear), Some(Law::Mu), Some(Law::A)] {
                let s = Settings { law, ..Settings::default() };
                let y = through(rate, &s, &x);
                let late = LATENCY + rate as usize / 8000 / 2;
                let win = if name == "noise" { n - late } else { rate as usize / 20 };
                let louder = y[late..]
                    .chunks_exact(win)
                    .zip(x.chunks_exact(win))
                    .filter(|(_, x)| rms(x) > 1e-3)
                    .map(|(y, x)| db(rms(y) / rms(x)))
                    .fold(-300.0, f64::max);
                let over = db(peak(&y) / trip);
                println!("{rate}, {name}, {law:?}: peak {over:+.2} dB, RMS {louder:+.3}");
                assert!(over <= 1.0, "{rate}, {name}, {law:?}: peak {over:+.2}");
                assert!(louder <= 0.15, "{rate}, {name}, {law:?}: RMS {louder:+.3}");
            }
        }
    }
}

// Both halves, and what every unit is held to.

/// Read once and not held to anything, there being no figure to hold them to.
#[test]
fn what_is_recorded() {
    let rate = 48_000;
    let s = Settings { dither: true, ..Settings::default() };
    let y = through(rate, &s, &sine(1000.0, HALF, 2 * rate as usize, rate)).split_off(rate as usize);
    let clean =
        through(rate, &held(8000.0), &sine(1000.0, HALF, 2 * rate as usize, rate)).split_off(rate as usize);
    let error: Vec<f64> = y.iter().zip(&clean).map(|(a, b)| a - b).collect();
    let power: f64 = spectrum(&error)[1..=20_000].iter().map(|a| a * a).sum();
    println!("held at 8 kHz, 8 bits, dithered: the error under 20 kHz {:.2} dBFS", 10.0 * libm::log10(power));
    // 1 bit has nothing of a tone at −6 dBFS: it's all under the first step's half.
    for bits in [2, 3, 4, 5] {
        println!(
            "{bits} bits, undithered: the error {:.2} dBFS",
            residual(&rounded(Law::Linear, bits, false))
        );
    }
    for law in [Law::Mu, Law::A] {
        for bits in [4, 12] {
            println!("{law:?}, {bits} bits, −20 dBFS: {:.2} dB over the error", snr(law, bits, -20.0));
        }
    }
    for hz in [16_000, 17_959, 20_000] {
        let got = lines(rate, hz, 1000);
        let image = got[hz as usize - 1000] - got[1000];
        println!("held at {hz}: the tone {:.3} dB, its first image {image:.2}", got[1000] - db(HALF));
    }
    for (name, [low, high]) in [("ccif", ccif(HALF)), ("smpte", smpte(HALF))] {
        let x = twin(low, high, 2 * rate as usize, rate);
        for s in [Settings::default(), rounded(Law::Linear, 8, false), held(8000.0)] {
            let y = through(rate, &s, &x);
            let made = products(&y, low.0, high.0, rate, rate as usize, rate as usize);
            let made: Vec<String> = made.iter().map(|(f, a)| format!("{f} Hz {:.1}", db(*a))).collect();
            println!("{name}, hold {}, {:?}: {}", s.hold, s.law, made.join(", "));
        }
    }
}

#[test]
fn it_is_as_late_as_it_says() {
    for rate in RATES {
        let late = |s: &Settings| {
            let y = settled(rate, s, 100.0, HALF);
            let x = sine(100.0, HALF, 2 * rate as usize, rate).split_off(rate as usize);
            let phase = |x: &[f64]| tone(x, 100.0, rate, 0, rate as usize).1;
            (phase(&x) - phase(&y)) / (2.0 * PI * 100.0 / f64::from(rate))
        };
        let (dry, wet) = (late(&neither()), late(&held(8000.0)));
        println!("{rate}: {dry:.3} samples late, {wet:.3} held at 8 kHz");
        assert!((dry - LATENCY as f64).abs() < 0.1, "{rate}: {dry}");
        // The hold's own, half its length, and the edges' quarter of a sample.
        let own = f64::from(rate) / 8000.0 / 2.0 + 0.25;
        assert!((wet - dry - own).abs() < 0.01, "{rate}: {}, not {own}", wet - dry);
    }
}

#[test]
fn its_facts_hold() {
    let out = Settings { on: false, ..Settings::default() };
    assert_eq!(unit(48_000, &out).facts(), Facts::THROUGH, "out, it isn't late");
    let trip = unit(48_000, &neither()).facts();
    assert_eq!((trip.latency, trip.mark, trip.aliasing), (6, Mark::Passes, Aliasing::None));
    let f = unit(48_000, &Settings::default()).facts();
    assert_eq!((f.latency, f.mark, f.aliasing), (6, Mark::Off, Aliasing::Effect));
    // The dither changes none of it. Its hiss isn't a tail, and is each channel's own, so it's left off here;
    // `a_part_is_the_whole_to_the_bit` has it.
    for s in every_way() {
        assert_eq!(unit(48_000, &s).facts(), unit(48_000, &Settings { dither: !s.dither, ..s }).facts());
    }
    let mut sets =
        vec![(44_100, held(8000.0)), (48_000, held(250.0)), (96_000, held(250.0)), (44_100, neither())];
    for bits in [1, 5, 8, 9, 10, 11, 16] {
        sets.extend(LAWS.map(|law| (48_000, rounded(law, bits, false))));
        sets.push((48_000, Settings { hold: true, rate: 1234.5, ..rounded(Law::Linear, bits, false) }));
    }
    std::thread::scope(|scope| {
        for part in sets.chunks(sets.len().div_ceil(4)) {
            scope.spawn(move || {
                for (rate, s) in part {
                    analyze_probe::facts_hold(|| unit(*rate, s), *rate)
                        .unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
                }
            });
        }
    });
}

/// A part from sample `n`, told so: the whole's to the bit, whether the sound begins there or was going on
/// and it was started early by what it remembers.
#[test]
fn a_part_is_the_whole_to_the_bit() {
    for rate in RATES {
        let mut sets = every_way();
        sets.extend([held(250.0), Settings { rate: 11_025.0, dither: true, ..Settings::default() }]);
        for s in sets {
            let part = |x: &[f64], from: usize| {
                let mut u = unit(rate, &s);
                u.seed(7);
                u.start_at(from as u64);
                run(u, &x[from..])
            };
            let n = 12_345;
            let mut x = vec![0.0; n];
            x.extend(word(rate));
            let (whole, begun) = (part(&x, 0), part(&x, n));
            // Dithered silence before is a hiss the way down still rings with.
            let ring = if s.dither { REACH } else { 0 };
            assert!(same(&whole[n + ring..], &begun[ring..]), "{rate}: the sound begins there, {s:?}");

            let mut x = noise(n, 1.0, 3);
            x.extend(word(rate));
            let Memory::Short(early) = unit(rate, &s).facts().memory else { panic!("no figure") };
            let (whole, joined) = (part(&x, 0), part(&x, n - early));
            assert!(same(&whole[n..], &joined[early..]), "{rate}: going on, {s:?}");
        }
    }
}

#[test]
fn the_seed_is_the_dithers() {
    let x = voice(48_000);
    let by = |seed: u64, s: &Settings| {
        let mut u = unit(48_000, s);
        u.seed(seed);
        run(u, &x)
    };
    for hold in [false, true] {
        let s = Settings { hold, dither: true, ..Settings::default() };
        assert!(same(&by(1, &s), &by(1, &s)) && !same(&by(1, &s), &by(2, &s)));
        let undithered = Settings { dither: false, ..s };
        assert!(same(&by(1, &undithered), &by(2, &undithered)));
    }
}

#[test]
fn each_channel_is_on_its_own_with_its_own_dither() {
    let rate = 48_000;
    let (l, r) = (voice(rate), noise(rate as usize, 0.8, 2));
    for s in every_way().into_iter().filter(|s| !s.dither) {
        let (mut a, mut b) = (l.clone(), r.clone());
        unit(rate, &s).process2(&mut a, &mut b);
        assert!(same(&a, &through(rate, &s, &l)) && same(&b, &through(rate, &s, &r)), "{s:?}");
    }
    for hold in [false, true] {
        let s = Settings { hold, dither: true, ..Settings::default() };
        let (mut a, mut b) = (l.clone(), l.clone());
        unit(rate, &s).process2(&mut a, &mut b);
        assert!(same(&a, &through(rate, &s, &l)) && !same(&a, &b));
    }
}

#[test]
fn the_same_bits_at_any_block_size() {
    for rate in RATES {
        let (l, r) = (voice(rate), noise(rate as usize, 0.8, 2));
        let apply = |u: &mut Crush, at: usize| {
            if at.is_multiple_of(1024) {
                let i = at / 1024;
                u.set(&Settings {
                    on: i % 13 != 6,
                    hold: i % 5 != 3,
                    rate: [8000.0, 250.0, 11_025.0, 20_000.0, 3333.3][i / 3 % 5],
                    law: BY_LAW[i / 2 % 4],
                    bits: (i % 16) as u32 + 1,
                    dither: i.is_multiple_of(3),
                    output: (i % 5) as f64 * -2.0,
                    mix: (i % 4) as f64 * 33.0,
                });
            }
        };
        rigs::blocks(|| unit(rate, &Settings::default()), apply, &l, &r);
    }
}

#[test]
fn every_output_is_finite() {
    for law in LAWS {
        let s = Settings { law: Some(law), bits: 1, dither: true, output: 24.0, ..Settings::default() };
        rigs::finite(|| unit(48_000, &s), 48_000);
    }
    // The laws don't know the rate; the hold does.
    for rate in RATES {
        rigs::finite(|| unit(rate, &Settings { mix: 50.0, ..held(250.0) }), rate);
    }
}

#[test]
fn a_tail_to_silence_takes_no_longer() {
    for s in [Settings::default(), neither()] {
        rigs::tail(&mut unit(48_000, &s), &voice(48_000), 48_000);
    }
}

/// `a` until a setting's changed to make it `b`, there from the next sample, and both all along.
fn changed(rate: u32, a: &Settings, b: &Settings, x: &[f64], at: usize) -> [Vec<f64>; 3] {
    let mut u = unit(rate, a);
    let mut y = x.to_vec();
    u.process(&mut y[..at]);
    u.set(b);
    u.process(&mut y[at..]);
    assert!(u.settled() && u.settings() == *b);
    [through(rate, a, x), through(rate, b, x), y]
}

/// How far a crossfade has gone at each sample.
fn weights(rate: u32, len: usize, at: usize) -> Vec<f64> {
    let n = samples(FADE_S, f64::from(rate));
    (0..len).map(|k| ((k + 1).saturating_sub(at) as f64 / n as f64).min(1.0)).collect()
}

/// Every switch's crossfade is a straight one between what the two settings give, `(1 − t)·a + t·b`. With
/// the hold on, the law's, the bits' and the dither's is made at 4×, before the way down, so that's where it's
/// a straight one: what comes out is the way down of `(1 − t)·a + t·b`.
#[test]
fn a_switch_crossfades() {
    for rate in RATES {
        let (x, at) = (word(rate), rate as usize / 10);
        let t = weights(rate, x.len(), at);
        for hold in [false, true] {
            let base = Settings { hold, ..Settings::default() };
            for (id, to) in [
                ("in", 0.0),
                ("hold", f64::from(u8::from(!hold))),
                ("law", 2.0),
                ("law", 0.0),
                ("bits", 3.0),
                ("dither", 1.0),
            ] {
                let mut other = base;
                assert!(other.set_by_id(id, to));
                for (a, b) in [(base, other), (other, base)] {
                    let [was, is, y] = changed(rate, &a, &b, &x, at);
                    let mixed = |a: &[f64], b: &[f64], over: usize| -> Vec<f64> {
                        a.iter().zip(b).enumerate().map(|(k, (a, b))| fade(*a, *b, t[k / over])).collect()
                    };
                    let want = if hold && !matches!(id, "in" | "hold") {
                        down(&mixed(&staircase(&x, rate, &a), &staircase(&x, rate, &b), OVER))
                    } else {
                        mixed(&was, &is, 1)
                    };
                    let off = null(&y, &want);
                    assert!(off <= 1e-15, "{rate}, hold {hold}, {id}: {off:e}");
                    // And how near that is to a crossfade of what comes out.
                    let off = null(&y, &mixed(&was, &is, 1));
                    if off > 1e-15 && rate == 48_000 {
                        println!("{id} to {to}: {:.1} dB from a crossfade after the way down", db(off));
                    }
                }
            }
        }
    }
}

/// The output and the mix, on nothing but the round trip, held as a key: `specs/shared.md`'s.
#[test]
fn a_held_output_and_mix_glide() {
    for rate in RATES {
        for id in ["output", "mix"] {
            let at = |v: f64| {
                let mut s = neither();
                s.set_by_id(id, v);
                s
            };
            rigs::held_key(
                || unit(rate, &neither()),
                |u, v| u.set(&at(v)),
                |u, v| assert!(u.settled() && u.settings() == at(v), "{id}: the last setting holds"),
                rate,
                &rigs::grid(controls(), id),
                id,
            );
        }
    }
}

/// The rates that jump the most on a 997 Hz tone with nothing moving, of 300 from 500 Hz to 20 kHz: it falls
/// near a crest and a trough by turns (measured 2026-12-24 at each host rate, held alone and rounded too).
const JUMPIEST: [f64; 8] = [2006.0, 2047.0, 2056.0, 2066.0, 2095.0, 2187.0, 2241.0, 2269.0];

/// The rate held as a key across its range and back: no jump bigger than there is with it still, a crush's
/// own steps being too bright for the rigs' other line. Still where it jumps most, and not at the ends alone
/// (2026-12-24): a 997 Hz tone held at 250 Hz falls at nearly the same place each time and hardly steps.
#[test]
fn a_held_rate_jumps_no_more_than_a_still_one() {
    std::thread::scope(|scope| {
        for rate in RATES {
            scope.spawn(move || {
                for base in [held(8000.0), Settings::default()] {
                    let at = |hz: f64| Settings { rate: hz, ..base };
                    let x = sine(rigs::HELD_HZ, level(-12.0), rigs::held_key_len(rate), rate);
                    let h = rigs::try_held_key(
                        &x,
                        4000.0,
                        || unit(rate, &base),
                        |u, v| u.set(&at(v)),
                        |u, v| assert!(u.settled() && u.settings() == at(v), "the last setting holds"),
                        rate,
                        &rigs::grid(controls(), "rate"),
                        &JUMPIEST,
                    );
                    assert!(h.out.iter().all(|v| v.is_finite()));
                    let most = h.bound / 1.1;
                    println!("{rate}, {:?}: {:.3} of the biggest with it still", base.law, h.step / most);
                    assert!(h.step <= most, "{rate}: {} against {most}", h.step);
                }
            });
        }
    });
}

/// From 8 to 2 kHz in a second, a new rate every 2 ms.
#[test]
fn a_glide_down_jumps_no_more_than_a_still_rate() {
    for rate in RATES {
        let mut y = sine(HZ, HALF, 2 * rate as usize, rate);
        let hop = rate as usize / 500;
        let mut u = unit(rate, &Settings::default());
        for (i, c) in y.chunks_mut(hop).enumerate() {
            let octaves = (i as f64 / 500.0 - 0.5).clamp(0.0, 1.0) * 2.0;
            u.set(&Settings { rate: 8000.0 * libm::exp2(-octaves), ..Settings::default() });
            u.process(c);
        }
        assert!(u.settled() && u.readouts().rate_hz == 2000.0 && y.iter().all(|v| v.is_finite()));
        let still = JUMPIEST
            .into_iter()
            .map(|hz| {
                rigs::largest_step(&settled(rate, &Settings { rate: hz, ..Settings::default() }, HZ, HALF), 0)
            })
            .fold(0.0, f64::max);
        let most = rigs::largest_step(&y, 0);
        println!("{rate}: {:.3} of the biggest with it still", most / still);
        assert!(most <= still, "{rate}: {most} against {still}");
    }
}

/// A new rate is reached in 5 ms, evenly in octaves, and exactly.
#[test]
fn the_rate_glides_in_octaves() {
    let mut u = unit(48_000, &Settings::default());
    u.process(&mut [0.0; 100]);
    u.set(&Settings { rate: 2000.0, ..Settings::default() });
    for (samples, want) in [(120, 4000.0), (60, 4000.0 / 2f64.sqrt()), (60, 2000.0)] {
        u.process(&mut vec![0.0; samples]);
        assert!((u.readouts().rate_hz - want).abs() < 1e-9, "{}", u.readouts().rate_hz);
    }
    assert_eq!(u.readouts().rate_hz, 2000.0);
}

#[test]
fn the_readouts() {
    let mut u = unit(48_000, &rounded(Law::Linear, 8, false));
    let mut x = vec![0.0; 4800];
    u.process(&mut x);
    let r = u.readouts();
    assert_eq!((r.gr_db, r.rate_hz, r.bits, r.clipped), (0.0, 0.0, 8, 0.0));
    assert_eq!((r.in_peak_db, r.out_peak_db), (-300.0, -300.0));
    // Steady at 2, with the hold on: a value in every six samples, all of them past full scale.
    let mut u = unit(48_000, &Settings::default());
    u.process(&mut vec![2.0; 4800]);
    u.process(&mut vec![2.0; 4800]);
    let r = u.readouts();
    assert_eq!((r.rate_hz, r.bits, r.clipped), (8000.0, 8, 1.0));
    assert!((r.in_peak_db - 6.0206).abs() < 1e-3 && r.out_peak_db.abs() < 1e-3, "{r:?}");
    // With the law off nothing is rounded, so nothing clips.
    let mut u = unit(48_000, &held(8000.0));
    u.process(&mut vec![2.0; 4800]);
    assert_eq!((u.readouts().bits, u.readouts().clipped), (0, 0.0));
    u.process(&mut []);
    assert_eq!((u.readouts().clipped, u.readouts().in_peak_db), (0.0, -300.0));
}

/// `idle` says what the sound says: where a control's idle, no setting of it moves a bit; where it isn't, one does.
#[test]
fn what_is_idle_does_nothing() {
    use dsp_control::Stage;
    let x = word(48_000);
    for s in every_way() {
        for c in controls().iter().filter(|c| c.id != "in") {
            let idle = <Crush as Stage>::idle(&s, c.id);
            let at = |v: f64| {
                let mut s = s;
                s.set_by_id(c.id, v);
                through(48_000, &s, &x)
            };
            let ends = match c.kind {
                Kind::Value { lo, hi, .. } => (lo, hi),
                Kind::Switch { .. } => (0.0, 1.0),
            };
            assert_eq!(idle.is_none(), !same(&at(ends.0), &at(ends.1)), "{}: {s:?}", c.id);
            if let Some(wake) = idle {
                let w = dsp_control::find(controls(), wake.control).unwrap();
                let mut awake = s;
                assert!(awake.set_by_id(wake.control, w.read(wake.control, wake.position).unwrap()));
                assert_eq!(<Crush as Stage>::idle(&awake, c.id), None);
            }
        }
    }
}
