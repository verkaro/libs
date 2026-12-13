//! How true the IR is to the room: synthetic rooms known exactly, measured, and what comes
//! back held against the room itself, not against a copy of it limited to the band.
//!
//! The room is a filter at the recorder's rate: its direct sound, reflections (some between two
//! samples) and a falling tail of noise. What's played is the plan's sweeps as a phone at its
//! own clock would play them, worked out at the recorder's instants.

use std::f64::consts::PI;

use realfft::RealFftPlanner;
use realfft::num_complex::Complex;

use crate::make::{Mics, Take, make};
use crate::sweep::{self, Plan};

/// The part of the spectrum the figures are over, Hz: inside the band's edges, where an IR
/// ought to be the room.
pub const INSIDE: (f64, f64) = (30.0, 18_000.0);

/// The direct sound's place in the room, seconds: room for what a band's edge rings ahead.
const DIRECT: f64 = 0.004;

fn noise(x: &mut u64) -> f64 {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    (*x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// `gain` arriving at `at` samples, which needn't be a whole number: a sinc, windowed (Kaiser,
/// 128 each side).
fn arrive(h: &mut [f64], at: f64, gain: f64) {
    const HALF: i64 = 128;
    let i0 = |x: f64| {
        let (mut sum, mut term) = (1.0, 1.0);
        for k in 1..40 {
            term *= (x / (2.0 * k as f64)).powi(2);
            sum += term;
        }
        sum
    };
    if at.fract() == 0.0 {
        h[at as usize] += gain;
        return;
    }
    for n in (at.floor() as i64 - HALF)..=(at.floor() as i64 + HALF) {
        if n < 0 || n as usize >= h.len() {
            continue;
        }
        let t = n as f64 - at;
        let u = t / (HALF + 1) as f64;
        if u.abs() >= 1.0 {
            continue;
        }
        let w = i0(10.0 * (1.0 - u * u).sqrt()) / i0(10.0);
        h[n as usize] += gain * w * (PI * t).sin() / (PI * t);
    }
}

/// A room ringing `rt` s, `secs` long: its direct sound, four reflections, and from 35 ms a
/// tail of noise falling 60 dB in `rt`. With `rt` 0, the direct sound alone.
pub fn room(rate: f64, rt: f64, secs: f64, seed: u64) -> Vec<f64> {
    let mut h = vec![0.0; (secs * rate) as usize];
    let direct = (DIRECT * rate).round();
    h[direct as usize] = 1.0;
    if rt <= 0.0 {
        return h;
    }
    for (ms, g) in [(7.013, -0.6), (13.0, 0.45), (21.4377, 0.35), (29.0, -0.3)] {
        arrive(&mut h, direct + ms / 1000.0 * rate, g);
    }
    let mut x = seed;
    let from = direct as usize + (0.035 * rate) as usize;
    // As strong a sample at any rate as at 48 kHz.
    let k = 0.05 * (48_000.0 / rate).sqrt();
    for (i, v) in h.iter_mut().enumerate().skip(from) {
        let t = (i as f64 - direct) / rate;
        *v += k * noise(&mut x) * 10f64.powf(-3.0 * t / rt);
    }
    h
}

fn spectrum(x: &[f64], n: usize, p: &mut RealFftPlanner<f64>) -> Vec<Complex<f64>> {
    let fwd = p.plan_fft_forward(n);
    let mut t = vec![0.0; n];
    let len = x.len().min(n);
    t[..len].copy_from_slice(&x[..len]);
    let mut s = fwd.make_output_vec();
    fwd.process(&mut t, &mut s).unwrap();
    s
}

fn back(mut s: Vec<Complex<f64>>, n: usize, p: &mut RealFftPlanner<f64>) -> Vec<f64> {
    s[0].im = 0.0;
    s.last_mut().unwrap().im = 0.0;
    let mut t = vec![0.0; n];
    p.plan_fft_inverse(n).process(&mut s, &mut t).unwrap();
    t.iter_mut().for_each(|v| *v /= n as f64);
    t
}

/// How the room is measured.
#[derive(Clone, Copy)]
pub struct How {
    pub plan: Plan,
    /// The recorder's rate.
    pub rate: u32,
    /// The phone's clock over the recorder's, ppm.
    pub ppm: f64,
    /// A speaker with its second harmonic 20 dB down at full level and its third 30.
    pub distorts: bool,
    /// The noise in the room, uniform, its peak.
    pub hiss: f64,
}

/// The recorder hears the room at this level.
const LEVEL: f64 = 0.5;

/// The sweep `t` s in, from a speaker that distorts: harmonics faded out under Nyquist.
fn harmonics(plan: &Plan, t: f64, rate: f64) -> f64 {
    if !(0.0..=plan.secs).contains(&t) {
        return 0.0;
    }
    let l = plan.secs / (sweep::F2 / sweep::F1).ln();
    let phase = 2.0 * PI * sweep::F1 * l * ((t / l).exp() - 1.0);
    let hz = sweep::F1 * (t / l).exp();
    let rise = |x: f64| x.clamp(0.0, 1.0);
    let env = sweep::PEAK * rise(t / 0.1) * rise((plan.secs - t) / 0.005);
    let below = |f: f64| 1.0 - rise((f - 0.4 * rate) / (0.05 * rate));
    -0.1 * env * env * (2.0 * phase).cos() / 2.0 * below(2.0 * hz)
        - 0.05 * env.powi(3) * (3.0 * phase).sin() / 4.0 * below(3.0 * hz)
}

/// What the recorder hears: the plan's sweeps played once, in each channel's room.
pub fn record(how: &How, rooms: &[Vec<f64>]) -> Vec<Vec<f32>> {
    let rate = how.rate as f64;
    let r = 1.0 + how.ppm * 1e-6;
    let plan = &how.plan;
    let len = (plan.length() / r * rate) as usize + 1;
    let n = len + rooms[0].len() + how.rate as usize;
    let played: Vec<f64> = (0..len)
        .map(|i| {
            let tau = i as f64 * r / rate;
            (0..plan.count)
                .map(|k| {
                    let t = tau - plan.start(k);
                    if !(0.0..=plan.secs).contains(&t) {
                        return 0.0;
                    }
                    plan.sweep(t) + if how.distorts { harmonics(plan, t, rate) } else { 0.0 }
                })
                .sum()
        })
        .collect();
    let mut p = RealFftPlanner::<f64>::new();
    let size = (len + rooms[0].len()).next_power_of_two();
    let sp = spectrum(&played, size, &mut p);
    let mut x = 7;
    rooms
        .iter()
        .map(|h| {
            let sh = spectrum(h, size, &mut p);
            let y = back(sp.iter().zip(&sh).map(|(a, b)| a * b).collect(), size, &mut p);
            (0..n)
                .map(|i| {
                    let v = if i < len + h.len() { LEVEL * y[i] } else { 0.0 };
                    (v + how.hiss * noise(&mut x)) as f32
                })
                .collect()
        })
        .collect()
}

/// What an IR is off by.
#[derive(Debug)]
pub struct Figures {
    /// How far from where it ought to be the IR sits, samples. A free-running recorder gives
    /// no true time, so this is a figure of its own, taken out before the others.
    pub late: f64,
    /// What's left of the difference from the room, inside [`INSIDE`], against the room, dB.
    pub residual: f64,
    /// The worst third octave inside, dB (its level, IR against room), and its centre, Hz.
    pub worst: (f64, f64),
    /// Third octaves from 20 Hz: centre, and the IR's level against the room's, dB.
    pub thirds: Vec<(f64, f64)>,
    /// The difference, inside, in each 100 ms from the direct sound, against the whole room, dB.
    pub over_time: Vec<f64>,
}

/// The IR `got`, its loudest arrival `lead` samples in, held against the room `h` it came from,
/// heard at [`LEVEL`].
pub fn compare(got: &[f64], lead: usize, h: &[f64], rate: f64) -> Figures {
    let mut p = RealFftPlanner::<f64>::new();
    let pre = lead as i64;
    let direct = (DIRECT * rate).round() as i64;
    // The room laid out as the IR is: its direct sound `pre` in.
    let mut want = vec![0.0; got.len()];
    for (i, v) in h.iter().enumerate() {
        let at = i as i64 - direct + pre;
        if at >= 0 && (at as usize) < want.len() {
            want[at as usize] = LEVEL * v;
        }
    }
    let n = (2 * got.len()).next_power_of_two();
    let (g, w) = (spectrum(got, n, &mut p), spectrum(&want, n, &mut p));
    let hz = |k: usize| k as f64 * rate / n as f64;
    let top = INSIDE.1.min(0.42 * rate);
    let inside = |k: usize| hz(k) >= INSIDE.0 && hz(k) <= top;
    // The delay between them: the cross spectrum's phase slope, found by trial and refined.
    let at = |late: f64| -> f64 {
        (0..g.len())
            .filter(|k| inside(*k))
            .map(|k| {
                let turn = 2.0 * PI * hz(k) / rate * late;
                (g[k] * w[k].conj() * Complex::from_polar(1.0, turn)).re
            })
            .sum()
    };
    // To the sample by their cross-correlation, within 20 ms; then finer by halves.
    let cross: Vec<Complex<f64>> =
        (0..g.len()).map(|k| if inside(k) { g[k] * w[k].conj() } else { Complex::new(0.0, 0.0) }).collect();
    let c = back(cross, n, &mut p);
    let reach = (0.02 * rate) as i64;
    let whole = (-reach..=reach)
        .max_by(|a, b| c[a.rem_euclid(n as i64) as usize].total_cmp(&c[b.rem_euclid(n as i64) as usize]))
        .unwrap();
    let mut late =
        (-4..=4).map(|i| whole as f64 + i as f64 / 4.0).max_by(|a, b| at(*a).total_cmp(&at(*b))).unwrap();
    let mut step = 0.25;
    for _ in 0..30 {
        step /= 2.0;
        for c in [late - step, late + step] {
            if at(c) > at(late) {
                late = c;
            }
        }
    }
    let turned: Vec<Complex<f64>> =
        (0..g.len()).map(|k| g[k] * Complex::from_polar(1.0, 2.0 * PI * hz(k) / rate * late)).collect();
    let diff: Vec<Complex<f64>> = turned.iter().zip(&w).map(|(a, b)| a - b).collect();
    let db = core_units::power_to_db_floored;
    let energy =
        |s: &[Complex<f64>]| (0..s.len()).filter(|k| inside(*k)).map(|k| s[k].norm_sqr()).sum::<f64>();
    let residual = db(energy(&diff) / energy(&w));
    let thirds: Vec<(f64, f64)> = (-17..=13)
        .map(|i| 1000.0 * 2f64.powf(i as f64 / 3.0))
        .filter_map(|c| {
            let (lo, hi) = (c * 2f64.powf(-1.0 / 6.0), c * 2f64.powf(1.0 / 6.0));
            if hi > 0.5 * rate {
                return None;
            }
            let power = |s: &[Complex<f64>]| {
                (0..s.len()).filter(|k| hz(*k) >= lo && hz(*k) < hi).map(|k| s[k].norm_sqr()).sum::<f64>()
            };
            Some((c, db(power(&turned) / power(&w))))
        })
        .collect();
    let worst = thirds
        .iter()
        .filter(|(c, _)| c * 2f64.powf(-1.0 / 6.0) >= 28.0 && c * 2f64.powf(1.0 / 6.0) <= top * 1.02)
        .fold((0.0f64, 0.0), |m, (c, d)| if d.abs() > m.0.abs() { (*d, *c) } else { m });
    // In time: the difference limited to the inside, window by window.
    let limited: Vec<Complex<f64>> =
        (0..diff.len()).map(|k| if inside(k) { diff[k] } else { Complex::new(0.0, 0.0) }).collect();
    let t = back(limited, n, &mut p);
    let total = energy(&w) * 2.0 / n as f64;
    let w100 = (0.1 * rate) as usize;
    let over_time = t[pre as usize - (0.001 * rate) as usize..got.len()]
        .chunks(w100)
        .map(|c| db(c.iter().map(|v| v * v).sum::<f64>() / total))
        .collect();
    Figures { late, residual, worst, thirds, over_time }
}

/// A room measured: the take, and what its first channel is off by.
pub fn measured(how: &How, h: &[f64]) -> (Take, Figures) {
    let rec = record(how, &[h.to_vec()]);
    let take = make(&rec, how.rate, &how.plan, Mics::Mono).unwrap().remove(0);
    let f = compare(&take.heard[0], take.pre, h, how.rate as f64);
    (take, f)
}

fn show(name: &str, take: &Take, f: &Figures) {
    let time: Vec<String> = f.over_time.iter().take(8).map(|v| format!("{v:.0}")).collect();
    let low: Vec<String> = f.thirds.iter().take(4).map(|(c, d)| format!("{c:.0}:{d:+.2}")).collect();
    let high: Vec<String> = f
        .thirds
        .iter()
        .filter(|(c, _)| *c > 9000.0)
        .map(|(c, d)| format!("{:.0}k:{d:+.3}", c / 1000.0))
        .collect();
    println!(
        "{name:<34} residual {:7.1} dB  worst third {:+.3} dB at {:5.0}  late {:+.3}  ppm {}  100ms [{}]\n{:34} low {}  high {}",
        f.residual,
        f.worst.0,
        f.worst.1,
        f.late,
        take.ppm.map_or("-".into(), |p| format!("{p:+.3}")),
        time.join(" "),
        "",
        low.join(" "),
        high.join(" "),
    );
}

fn quick(secs: f64) -> How {
    How { plan: Plan::new(secs, 2, 8.0, 48000).unwrap(), rate: 48000, ppm: 37.0, distorts: false, hiss: 0.0 }
}

/// The worst third octave inside is within `db` of the room's.
fn flat(f: &Figures, db: f64) {
    assert!(f.worst.0.abs() <= db, "{:+.4} dB at {:.0} Hz", f.worst.0, f.worst.1);
}

// What these pin was measured on 2026-11-29. Tighten them; never loosen one.

/// With no noise and a clean speaker, the uncut IR is the room, clocks apart and all.
#[test]
fn the_uncut_ir_is_the_room() {
    let h = room(48000.0, 1.0, 2.0, 5);
    let (_, f) = measured(&quick(10.0), &h);
    assert!(f.residual < -90.0, "{:.1} dB", f.residual);
    flat(&f, 0.002);
}

/// A short sweep keeps less ahead of the arrival, since its harmonics come sooner.
#[test]
fn a_short_sweep_is_nearly_as_true() {
    let how = How { plan: Plan::new(2.0, 2, 1.5, 48000).unwrap(), ..quick(10.0) };
    let h = room(48000.0, 0.3, 1.0, 5);
    let (take, f) = measured(&how, &h);
    assert_eq!(take.pre, 4816, "half the second harmonic's lead");
    assert!(f.residual < -65.0, "{:.1} dB", f.residual);
    flat(&f, 0.01);
}

/// A room still ringing when the second harmonic is due has the harmonic's tail on its start:
/// a longer sweep sends it earlier.
#[test]
fn a_longer_sweep_keeps_distortion_off_a_long_room() {
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("skipped: slow, set FAMILY_SLOW=1 to run it");
        return;
    }
    let h = room(48000.0, 2.5, 4.0, 5);
    let at = |secs| measured(&How { distorts: true, ..quick(secs) }, &h).1;
    let (ten, thirty) = (at(10.0), at(30.0));
    println!(
        "2.5 s room, distorting speaker: {:.1} dB on 10 s sweeps, {:.1} on 30 s",
        ten.residual, thirty.residual
    );
    assert!(ten.residual < -45.0, "{:.1} dB", ten.residual);
    assert!(thirty.residual < ten.residual - 20.0, "{:.1} dB", thirty.residual);
    flat(&ten, 0.02);
}

/// The trimmed IR is cut just before its onset, which takes what the band's low edge rings
/// ahead of it: the cut, not the measuring, is what's left between it and the room.
#[test]
fn the_trim_costs_what_it_did() {
    let h = room(48000.0, 0.3, 1.0, 5);
    let (take, kept) = measured(&quick(5.0), &h);
    let cut = compare_trimmed(&take, &h, 48000.0);
    assert!(kept.residual < -90.0 && cut.residual < -40.0, "{:.1} and {:.1} dB", kept.residual, cut.residual);
}

/// The figures for a run of conditions, printed: `cargo test -p room-sweep survey -- --ignored
/// --nocapture`.
#[test]
#[ignore]
fn survey() {
    let base = How {
        plan: Plan::new(10.0, 4, 8.0, 48000).unwrap(),
        rate: 48000,
        ppm: 0.0,
        distorts: false,
        hiss: 0.0,
    };
    let cases: Vec<(&str, How, f64, f64)> = vec![
        ("a wire, clocks alike, silent", base, 0.0, 0.5),
        ("a wire, +37 ppm", How { ppm: 37.0, ..base }, 0.0, 0.5),
        ("rt 0.3, silent", base, 0.3, 1.0),
        ("rt 0.3, +37 ppm", How { ppm: 37.0, ..base }, 0.3, 1.0),
        ("rt 0.3, -50 ppm", How { ppm: -50.0, ..base }, 0.3, 1.0),
        ("rt 1.0, silent", base, 1.0, 2.0),
        ("rt 2.5, silent", base, 2.5, 4.0),
        ("rt 0.3, distorting", How { distorts: true, ..base }, 0.3, 1.0),
        ("rt 2.5, distorting", How { distorts: true, ..base }, 2.5, 4.0),
        ("rt 0.3, hiss 1e-4", How { hiss: 1e-4, ..base }, 0.3, 1.0),
        ("rt 0.3, 44.1k", How { rate: 44100, ppm: 20.0, ..base }, 0.3, 1.0),
        ("rt 0.3, 96k", How { rate: 96000, ppm: 20.0, ..base }, 0.3, 1.0),
        (
            "rt 0.3, 2 s sweeps",
            How { plan: Plan::new(2.0, 4, 1.5, 48000).unwrap(), ppm: 37.0, ..base },
            0.3,
            1.0,
        ),
        ("all at once, rt 1.0", How { ppm: 37.0, distorts: true, hiss: 1e-4, ..base }, 1.0, 2.0),
    ];
    for (name, how, rt, secs) in cases {
        let h = room(how.rate as f64, rt, secs, 5);
        let (take, f) = measured(&how, &h);
        show(name, &take, &f);
    }
}

/// The same for the trimmed IR, put back where it was cut from and at its level.
pub fn compare_trimmed(take: &Take, h: &[f64], rate: f64) -> Figures {
    let t = take.trimmed();
    let gain = core_units::db_to_gain(t.gain);
    let mut back = vec![0.0; take.heard[0].len()];
    for (i, v) in t.ir[0].iter().enumerate() {
        back[t.from + i] = *v as f64 / gain;
    }
    compare(&back, take.pre, h, rate)
}

/// What lays a noise over a sweep.
#[derive(Clone, Copy)]
pub enum Spoil {
    /// Five samples at `level`.
    Click,
    /// `secs` of noise.
    Burst,
    /// `secs` of a 100 Hz hum and its harmonics.
    Hum,
}

/// A noise laid on sweep `k` (from 0), `into` s after it starts.
pub fn spoil(rec: &mut [Vec<f32>], how: &How, what: Spoil, k: u32, into: f64, secs: f64, level: f64) {
    let rate = how.rate as f64;
    let from = ((how.plan.start(k) + into) / (1.0 + how.ppm * 1e-6) * rate) as usize;
    let mut x = 31 + k as u64;
    let len = match what {
        Spoil::Click => 5,
        _ => (secs * rate) as usize,
    };
    for c in rec {
        for (i, v) in c[from..from + len].iter_mut().enumerate() {
            let t = i as f64 / rate;
            let add = match what {
                Spoil::Click => 1.0,
                Spoil::Burst => noise(&mut x),
                Spoil::Hum => [100.0, 200.0, 300.0].iter().map(|f| (2.0 * PI * f * t).sin() / 3.0).sum(),
            };
            *v += (level * add) as f32;
        }
    }
}

/// How far `a` is from `b`, against `b`, dB.
pub fn apart(a: &[f64], b: &[f64]) -> f64 {
    let e: f64 = a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum();
    core_units::power_to_db_floored(e / b.iter().map(|y| y * y).sum::<f64>())
}

/// Four noisy sweeps of a room, and the take made from them clean.
fn four() -> (How, Vec<f64>, Vec<Vec<f32>>, Take) {
    let how = How {
        plan: Plan::new(3.0, 4, 2.0, 48000).unwrap(),
        rate: 48000,
        ppm: 25.0,
        distorts: false,
        hiss: 1e-4,
    };
    let h = room(48000.0, 0.8, 1.5, 5);
    let rec = record(&how, std::slice::from_ref(&h));
    let take = make(&rec, 48000, &how.plan, Mics::Mono).unwrap().remove(0);
    (how, h, rec, take)
}

/// A steady noise spoils nothing: no slice is left out, so the IR is the plain average, as true
/// as if slices were never looked at.
#[test]
fn a_clean_take_has_nothing_left_out() {
    let (_, _, _, take) = four();
    for s in &take.sweeps {
        assert!(s.used && s.share == 0.0 && s.spoiled.is_empty(), "{s:?}");
    }
    // Four sweeps in a steady noise: about 6 dB under one's.
    let quieter = take.quieter.unwrap();
    assert!((quieter - 6.0).abs() < 1.0, "{quieter}");
}

/// A click, a burst and a hum, each laid on one sweep at a known place: only that sweep loses
/// slices, only there, and the IR comes out as the clean take's.
#[test]
fn only_what_was_spoiled_is_left_out() {
    let (how, _, clean, base) = four();
    // What, on which sweep, how far into it, for how long, how loud, and the most the IR may
    // differ from the clean take's, dB.
    let cases = [
        (Spoil::Click, 1, 1.2, 0.0, 0.8, -100.0),
        (Spoil::Burst, 2, 0.9, 0.3, 0.2, -90.0),
        (Spoil::Hum, 0, 1.2, 0.7, 0.05, -95.0),
    ];
    for (n, (what, k, into, secs, level, most)) in cases.into_iter().enumerate() {
        let mut rec = clean.clone();
        spoil(&mut rec, &how, what, k, into, secs, level);
        let t = make(&rec, 48000, &how.plan, Mics::Mono).unwrap().remove(0);
        let off = apart(&t.heard[0], &base.heard[0]);
        assert!(off < most, "sweep {k}: {off:.1} dB from the clean take");
        for (i, s) in t.sweeps.iter().enumerate() {
            assert!(s.used, "{s:?}");
            assert_eq!(s.share > 0.0, i == k as usize, "{s:?}");
        }
        // Said where it was, in the recording's own time.
        let at = (how.plan.start(k) + into) / (1.0 + how.ppm * 1e-6);
        let spans = &t.sweeps[k as usize].spoiled;
        let (from, to) = (spans[0].0, spans.last().unwrap().1);
        assert!((from - at).abs() < 0.15 && (to - at - secs).abs() < 0.15, "{at:.2} for {secs}: {spans:?}");
        if n == 0 {
            assert_eq!(t, make(&rec, 48000, &how.plan, Mics::Mono).unwrap().remove(0), "the same twice");
        }
    }
}

/// Noise over the whole of a sweep takes it out whole.
#[test]
fn a_sweep_spoiled_throughout_is_left_out_whole() {
    let (how, h, mut rec, base) = four();
    spoil(&mut rec, &how, Spoil::Burst, 3, 0.0, 3.9, 0.05);
    let t = make(&rec, 48000, &how.plan, Mics::Mono).unwrap().remove(0);
    assert_eq!(t.sweeps.iter().map(|s| s.used).collect::<Vec<_>>(), [true, true, true, false]);
    assert_eq!(t.sweeps[3].share, 1.0);
    // As true as three good sweeps: in a steady noise, 1.25 dB under four.
    let off = |t: &Take| compare(&t.heard[0], t.pre, &h, 48000.0).residual;
    assert!(off(&t) < off(&base) + 2.0, "{:.1} against {:.1} dB", off(&t), off(&base));
}

/// A recording down a wire, its sweeps the same but for their rounding: nothing is left out.
#[test]
fn a_perfect_recording_has_nothing_left_out() {
    let plan = Plan::new(3.0, 4, 2.0, 48000).unwrap();
    let q = 8_388_607.0;
    let wire: Vec<f32> = plan.samples().iter().map(|v| (v * q).round() / q).collect();
    let t = make(&[wire], 48000, &plan, Mics::Mono).unwrap().remove(0);
    assert!(t.sweeps.iter().all(|s| s.used && s.share == 0.0), "{:?}", t.sweeps);
}

/// With two sweeps neither can be trusted over the other: nothing is left out.
#[test]
fn two_sweeps_are_only_averaged() {
    let how = How { plan: Plan::new(3.0, 2, 2.0, 48000).unwrap(), ..four().0 };
    let h = room(48000.0, 0.8, 1.5, 5);
    let mut rec = record(&how, std::slice::from_ref(&h));
    spoil(&mut rec, &how, Spoil::Burst, 1, 0.9, 0.3, 0.2);
    let t = make(&rec, 48000, &how.plan, Mics::Mono).unwrap().remove(0);
    assert!(t.sweeps.iter().all(|s| s.used && s.share == 0.0), "{:?}", t.sweeps);
}
