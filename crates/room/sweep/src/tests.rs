//! The sweep's and the IR's tests came from dexter-place's `crates/measure/src/tests.rs`
//! (`VENDORED.md`); its tests of files and notes belong to the tool that writes them. Synthetic
//! rooms only.

use crate::sweep::{self, Plan, Sweep};

#[test]
fn the_sweep_is_laid_out_as_planned() {
    let p = Plan::new(Plan::SECS, Plan::COUNT, Plan::GAP, 48000).unwrap();
    let s = p.samples();
    assert_eq!(s.len(), ((8.5 + 4.0 * 18.0) * 48000.0) as usize);
    let peak = s.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!((peak as f64 - sweep::PEAK).abs() < 1e-4, "{peak}");
    // Silence where it should be; sound where it should be.
    let at = |t: f64| (t * 48000.0) as usize;
    assert!(s[..at(0.5)].iter().all(|v| *v == 0.0));
    assert!(s[at(5.5)..at(8.5)].iter().all(|v| *v == 0.0));
    for k in 0..4 {
        let from = p.start(k);
        assert!(s[at(from + 10.0) + 1..at(from + 18.0)].iter().all(|v| *v == 0.0), "the gap after {k}");
        assert!(s[at(from + 5.0)..at(from + 5.01)].iter().any(|v| v.abs() > 0.5));
    }
    // Its frequency at a time: 20 Hz to 20 kHz exponentially, so 632 Hz halfway.
    let half = &s[at(p.start(0) + 4.95)..at(p.start(0) + 4.95) + 4800];
    let crossings = half.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
    assert!((crossings as f64 / 0.1 - 632.0).abs() < 20.0, "{crossings}");
}

#[test]
fn a_plan_is_refused_saying_why() {
    assert!(Plan::new(0.5, 4, 8.0, 48000).unwrap_err().contains("1 to 60"));
    assert!(Plan::new(10.0, 0, 8.0, 48000).unwrap_err().contains("1 to 16"));
    assert!(Plan::new(10.0, 4, 8.05, 48000).unwrap_err().contains("tenths"));
    assert!(Plan::new(10.0, 4, 8.0, 22050).unwrap_err().contains("44100"));
}

#[test]
fn a_sweep_file_is_known_again_from_its_samples() {
    for p in [Plan::new(10.0, 4, 8.0, 48000).unwrap(), Plan::new(2.5, 1, 3.5, 44100).unwrap()] {
        assert_eq!(Plan::of(&p.samples(), p.rate), Some(p));
        // As a 24-bit file gives it back.
        let q: Vec<f32> = p.samples().iter().map(|v| (v * 8_388_607.0).round() / 8_388_607.0).collect();
        assert_eq!(Plan::of(&q, p.rate), Some(p));
    }
    assert_eq!(Plan::new(2.5, 1, 3.5, 44100).unwrap().name(), "sweep-2.5s-1x-3.5s-44.1k.flac");
    // Something else isn't a sweep.
    assert_eq!(Plan::of(&vec![0.25; 48000 * 20], 48000), None);
}

/// A file dexter-place wrote was made with the standard library's arithmetic, to 20 kHz at every
/// rate, faded in over 0.1 s and out over 5 ms: worked out so here, it's still a plan's.
#[test]
fn a_sweep_worked_out_as_place_did_is_still_known() {
    use std::f64::consts::PI;
    for rate in [44100u32, 48000] {
        let p = Plan::new(10.0, 2, 8.0, rate).unwrap();
        let rise = |t: f64, len: f64| 0.5 - 0.5 * (PI * (t / len).clamp(0.0, 1.0)).cos();
        let l = 10.0 / (20000.0f64 / 20.0).ln();
        let sweep = |t: f64| {
            if !(0.0..=10.0).contains(&t) {
                return 0.0;
            }
            sweep::PEAK
                * (2.0 * PI * 20.0 * l * ((t / l).exp() - 1.0)).sin()
                * rise(t, 0.1)
                * rise(10.0 - t, 0.005)
        };
        let n = ((8.5 + 2.0 * 18.0) * rate as f64).round() as usize;
        let made: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f64 / rate as f64;
                if (0.5..5.5).contains(&t) {
                    let tone = t - 0.5;
                    (sweep::PEAK
                        * (2.0 * PI * 1000.0 * tone).sin()
                        * rise(tone, 0.01)
                        * rise(5.0 - tone, 0.01)) as f32
                } else {
                    (sweep(t - 8.5) + sweep(t - 26.5)) as f32
                }
            })
            .collect();
        assert_eq!(Plan::of(&made, rate), Some(p), "{rate}");
    }
}

#[test]
fn a_sweep_tops_out_under_nyquist_where_it_must() {
    assert_eq!(Sweep::top_for(48000.0), 20000.0);
    assert_eq!(Sweep::top_for(44100.0), 0.45 * 44100.0);
    let s = Sweep { secs: 2.0, top: 20000.0 };
    let x = s.samples(48000);
    assert_eq!(x.len(), 96000);
    assert_eq!((x[0], s.at(-0.1), s.at(2.1)), (0.0, 0.0, 0.0));
    // A plan's is the same sweep, at its peak.
    let p = Plan::new(2.0, 1, 1.5, 48000).unwrap();
    assert!(x.iter().enumerate().all(|(k, v)| p.sweep(k as f64 / 48000.0) == sweep::PEAK * v));
}

// ---------- an IR made from a recording ----------

use crate::make::{Mics, TRIM_PEAK_DB, lead, make};
use realfft::RealFftPlanner;

/// A seeded number from −1 to 1.
fn noise(x: &mut u64) -> f64 {
    *x ^= *x << 13;
    *x ^= *x >> 7;
    *x ^= *x << 17;
    (*x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
}

/// A room: its direct sound `delay` ms in, a few reflections, then a tail of noise falling 60 dB
/// in `rt` s; half a second at `rate`.
fn room(rate: f64, delay: f64, rt: f64, seed: u64) -> Vec<f64> {
    let n = (0.5 * rate) as usize;
    let mut h = vec![0.0; n];
    let at = |ms: f64| (ms / 1000.0 * rate) as usize;
    h[at(delay)] = 1.0;
    for (ms, g) in [(7.0, -0.6), (13.0, 0.45), (21.0, 0.35), (29.0, -0.3)] {
        h[at(delay + ms)] += g;
    }
    let mut x = seed;
    for (i, v) in h.iter_mut().enumerate().skip(at(delay + 35.0)) {
        let t = (i - at(delay)) as f64 / rate;
        *v += 0.3 * noise(&mut x) * 10f64.powf(-3.0 * t / rt);
    }
    h
}

/// `a` convolved with `b`, by FFT.
fn convolve(a: &[f64], b: &[f64]) -> Vec<f64> {
    let n = (a.len() + b.len()).next_power_of_two();
    let mut p = RealFftPlanner::<f64>::new();
    let (fwd, inv) = (p.plan_fft_forward(n), p.plan_fft_inverse(n));
    let spec = |x: &[f64]| {
        let mut t = vec![0.0; n];
        t[..x.len()].copy_from_slice(x);
        let mut s = fwd.make_output_vec();
        fwd.process(&mut t, &mut s).unwrap();
        s
    };
    let (sa, sb) = (spec(a), spec(b));
    let mut s: Vec<_> = sa.iter().zip(&sb).map(|(x, y)| x * y / n as f64).collect();
    let mut t = vec![0.0; n];
    inv.process(&mut s, &mut t).unwrap();
    t.truncate(a.len() + b.len() - 1);
    t
}

/// `h` limited to the band the IR is made over.
fn banded(h: &[f64], rate: f64) -> Vec<f64> {
    let n = (2 * h.len()).next_power_of_two();
    let mut p = RealFftPlanner::<f64>::new();
    let (fwd, inv) = (p.plan_fft_forward(n), p.plan_fft_inverse(n));
    let mut t = vec![0.0; n];
    t[..h.len()].copy_from_slice(h);
    let mut s = fwd.make_output_vec();
    fwd.process(&mut t, &mut s).unwrap();
    for (k, v) in s.iter_mut().enumerate() {
        *v *= crate::band(k as f64 * rate / n as f64, rate) / n as f64;
    }
    inv.process(&mut s, &mut t).unwrap();
    t.truncate(h.len());
    t
}

/// The best match between an IR made and the room it came from, banded: their correlation,
/// each from just before its onset, over 0.3 s, at the best lag to a 32nd of a frame (an IR
/// made may be any fraction of a frame from where the room's is: a delay, nothing more).
fn likeness(made: &[f32], room: &[f64], rate: f64) -> f64 {
    let made: Vec<f64> = made.iter().map(|v| *v as f64).collect();
    let onset = |x: &[f64]| {
        let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
        x.iter().position(|v| v.abs() >= peak / 10.0).unwrap()
    };
    let len = (0.3 * rate) as usize;
    let from = |x: &[f64]| {
        let o = onset(x).saturating_sub(16);
        x[o..(o + len).min(x.len())].to_vec()
    };
    let (a, b) = (from(&made), from(room));
    const UP: usize = 32;
    let n = (2 * len).next_power_of_two();
    let mut p = RealFftPlanner::<f64>::new();
    let fwd = p.plan_fft_forward(n);
    let spec = |x: &[f64]| {
        let mut t = vec![0.0; n];
        t[..x.len()].copy_from_slice(x);
        let mut s = fwd.make_output_vec();
        fwd.process(&mut t, &mut s).unwrap();
        s
    };
    let (sa, sb) = (spec(&a), spec(&b));
    let inv = p.plan_fft_inverse(n * UP);
    let mut up = inv.make_input_vec();
    for (k, (x, y)) in sa.iter().zip(&sb).enumerate() {
        up[k] = x * y.conj() * if k == n / 2 { 0.5 } else { 1.0 };
    }
    let mut t = vec![0.0; n * UP];
    inv.process(&mut up, &mut t).unwrap();
    let reach = (8 * UP) as i64;
    let best = (-reach..=reach).map(|i| t[i.rem_euclid((n * UP) as i64) as usize]).fold(f64::MIN, f64::max);
    let e = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>();
    best / n as f64 / (e(&a) * e(&b)).sqrt()
}

/// The sweep `t` s in, as a speaker that distorts plays it: its second and third harmonics,
/// 20 and 30 dB down, each faded out before it would reach the recorder's Nyquist (its
/// anti-alias filter), as a real recording has them.
fn distorted(plan: &Plan, t: f64, rate: f64) -> f64 {
    use std::f64::consts::PI;
    if !(0.0..=plan.secs).contains(&t) {
        return 0.0;
    }
    let l = plan.secs / (sweep::F2 / sweep::F1).ln();
    let phase = 2.0 * PI * sweep::F1 * l * ((t / l).exp() - 1.0);
    let hz = sweep::F1 * (t / l).exp();
    let rise = |x: f64| x.clamp(0.0, 1.0);
    let env = sweep::PEAK * rise(t / 0.1) * rise((plan.secs - t) / 0.005);
    let below = |f: f64| 1.0 - rise((f - 0.4 * rate) / (0.05 * rate));
    let fundamental = plan.sweep(t);
    fundamental
        - 0.1 * env * env * (2.0 * phase).cos() / 2.0 * below(2.0 * hz)
        - 0.05 * env.powi(3) * (3.0 * phase).sin() / 4.0 * below(3.0 * hz)
}

/// What a recorder at `rate` hears: `plan` played once for each of `rooms` (each take's room,
/// each channel's), a few seconds apart, by a phone whose clock is `r` times the recorder's,
/// through a speaker that distorts, with the room's noise, and a burst of noise over sweep
/// `spoil` (take, sweep) if said.
fn record(
    plan: &Plan,
    rate: f64,
    r: f64,
    rooms: &[Vec<Vec<f64>>],
    spoil: Option<(usize, u32)>,
) -> Vec<Vec<f32>> {
    let between = 3.0;
    let take_len = plan.length() + between;
    let n = ((take_len * rooms.len() as f64) / r * rate) as usize + rate as usize;
    let chans = rooms[0].len();
    let mut out = vec![vec![0.0f64; n]; chans];
    for (t, room) in rooms.iter().enumerate() {
        // The take, played: tone and sweeps, at the phone's clock, distorted by the speaker.
        let first = (t as f64 * take_len / r * rate) as usize;
        let len = (plan.length() / r * rate) as usize + 1;
        let played: Vec<f64> = (0..len)
            .map(|i| {
                let tau = i as f64 * r / rate;
                let tone = tau - sweep::LEAD;
                if (0.0..sweep::TONE).contains(&tone) {
                    sweep::PEAK * (2.0 * std::f64::consts::PI * sweep::TONE_HZ * tone).sin()
                } else {
                    (0..plan.count).map(|k| distorted(plan, tau - plan.start(k), rate)).sum()
                }
            })
            .collect();
        for (c, h) in room.iter().enumerate() {
            for (i, v) in convolve(&played, h).iter().enumerate() {
                if first + i < n {
                    out[c][first + i] += 0.5 * v;
                }
            }
        }
        if let Some((st, k)) = spoil
            && st == t
        {
            let from = first + ((plan.start(k) + 0.3) / r * rate) as usize;
            let mut x = 99;
            for c in &mut out {
                for v in &mut c[from..from + (0.3 * rate) as usize] {
                    *v += 0.2 * noise(&mut x);
                }
            }
        }
    }
    let mut x = 7;
    out.iter().map(|c| c.iter().map(|v| (v + 1e-4 * noise(&mut x)) as f32).collect()).collect()
}

#[test]
fn a_room_comes_back_from_its_sweep_through_drifting_clocks() {
    let plan = Plan::new(2.0, 4, 1.5, 48000).unwrap();
    for (rate, r) in [(48000.0, 1.0 + 37e-6), (96000.0, 1.0 - 52e-6)] {
        let (near, far) = (room(rate, 3.0, 0.25, 1), room(rate, 9.0, 0.25, 2));
        let rec = record(&plan, rate, r, &[vec![near.clone()], vec![far.clone()]], Some((0, 2)));
        let takes = make(&rec, rate as u32, &plan, Mics::Mono).unwrap();
        assert_eq!(takes.len(), 2, "two takes, told apart by their spacing");
        for (t, h) in takes.iter().zip([&near, &far]) {
            let ppm = t.ppm.unwrap();
            assert!((ppm - (r - 1.0) * 1e6).abs() < 0.5, "{ppm} ppm at {rate} Hz");
            let cut = t.trimmed();
            let like = likeness(&cut.ir[0], &banded(h, rate), rate);
            assert!(like > 0.995, "{like} at {rate} Hz");
            assert!(t.range > 40.0, "{}", t.range);
            let peak = cut.ir[0].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!((20.0 * (peak as f64).log10() - TRIM_PEAK_DB).abs() < 0.01, "peaks at −3 dBFS");
        }
        // Only the spoiled sweep's spoiled slices are left out: every sweep is still in.
        assert!(takes[0].sweeps.iter().all(|s| s.used), "{:?}", takes[0].sweeps);
        let sliced: Vec<bool> = takes[0].sweeps.iter().map(|s| s.share > 0.0).collect();
        assert_eq!(sliced, [false, false, true, false], "{:?}", takes[0].sweeps);
        assert!(takes[1].sweeps.iter().all(|s| s.used));
        assert_eq!(takes[1].sweeps.iter().map(|s| s.number).collect::<Vec<_>>(), [1, 2, 3, 4]);
    }
}

#[test]
fn m_s_is_decoded_to_left_and_right() {
    let plan = Plan::new(2.0, 3, 1.5, 48000).unwrap();
    let rate = 48000.0;
    let (m, s) =
        (room(rate, 3.0, 0.25, 3), room(rate, 3.0, 0.25, 4).iter().map(|v| v * 0.5).collect::<Vec<_>>());
    let rec = record(&plan, rate, 1.0 + 20e-6, &[vec![m.clone(), s.clone()]], None);
    let t = &make(&rec, 48000, &plan, Mics::Ms(1.0)).unwrap()[0];
    let l: Vec<f64> = m.iter().zip(&s).map(|(m, s)| m + s).collect();
    let r: Vec<f64> = m.iter().zip(&s).map(|(m, s)| m - s).collect();
    let cut = t.trimmed();
    assert!(likeness(&cut.ir[0], &banded(&l, rate), rate) > 0.995);
    assert!(likeness(&cut.ir[1], &banded(&r, rate), rate) > 0.995);
    // Kept as the mics heard it, and decoded on the way out, so the width can be chosen again.
    let ir = t.ir();
    assert!((0..t.heard[0].len()).all(|i| ir[0][i] == t.heard[0][i] + t.heard[1][i]));
    let mut wider = t.clone();
    wider.mics = Mics::Ms(0.0);
    assert_eq!(wider.ir()[0], t.heard[0]);
    assert_eq!(wider.ir()[1], t.heard[0]);
    // Mono hears the first channel alone; stereo wants two.
    let mono = &make(&rec, 48000, &plan, Mics::Mono).unwrap()[0];
    assert_eq!(mono.heard.len(), 1);
    assert!(make(&rec[..1], 48000, &plan, Mics::Stereo).unwrap_err().contains("stereo needs 2"));
}

#[test]
fn one_sweep_alone_says_its_clocks_cant_be_measured() {
    let plan = Plan::new(2.0, 1, 1.5, 48000).unwrap();
    let rate = 48000.0;
    let h = room(rate, 3.0, 0.25, 5);
    let rec = record(&plan, rate, 1.0, &[vec![h.clone()]], None);
    let t = &make(&rec, 48000, &plan, Mics::Mono).unwrap()[0];
    assert_eq!(t.ppm, None);
    assert!(likeness(&t.trimmed().ir[0], &banded(&h, rate), rate) > 0.995);
    // Silence isn't a sweep.
    assert!(make(&[vec![0.0; 48000 * 30]], 48000, &plan, Mics::Mono).unwrap_err().contains("no sweep found"));
}

#[test]
fn the_ir_is_kept_uncut_at_its_level_against_the_sweep() {
    let plan = Plan::new(2.0, 3, 1.5, 48000).unwrap();
    let rate = 48000.0;
    let h = room(rate, 3.0, 0.25, 8);
    // `record` hears the room at half the level it's played.
    let rec = record(&plan, rate, 1.0, &[vec![h.clone()]], None);
    let t = &make(&rec, 48000, &plan, Mics::Mono).unwrap()[0];
    // All of it: from before the arrival to nine tenths of the gap.
    assert_eq!(t.pre, (lead(&plan) * rate) as usize);
    assert_eq!(t.heard[0].len(), t.pre + (1.5 * rate * 0.9) as usize);
    assert!(t.heard[0].len() > t.cut && t.onset > 0, "{} {} {}", t.onset, t.cut, t.heard[0].len());
    // At its level: its energy over the room's own, within the band, is the half.
    let energy = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>();
    let mut padded = h.clone();
    padded.resize(t.heard[0].len(), 0.0);
    let level = (energy(&t.heard[0]) / energy(&banded(&padded, rate))).sqrt();
    assert!((20.0 * (level / 0.5).log10()).abs() < 0.1, "{level}");
    // The cut is made on the way out, and takes nothing from the take.
    let before = t.clone();
    let cut = t.trimmed();
    assert_eq!(*t, before);
    assert_eq!(cut.ir[0].len(), cut.to - cut.from);
    assert!(cut.from < t.onset && cut.to >= t.cut.min(t.heard[0].len()));
    let gain = 10f64.powf(cut.gain / 20.0);
    let inside = cut.ir[0].len() / 2;
    let want = (t.heard[0][cut.from + inside] * gain) as f32;
    assert!((cut.ir[0][inside] - want).abs() <= 1e-6 * want.abs(), "{} {want}", cut.ir[0][inside]);
}

#[test]
fn the_same_recording_makes_the_same_bits() {
    let plan = Plan::new(2.0, 3, 1.5, 48000).unwrap();
    let rate = 48000.0;
    let rec = record(&plan, rate, 1.0 + 25e-6, &[vec![room(rate, 3.0, 0.25, 8)]], Some((0, 1)));
    let a = make(&rec, 48000, &plan, Mics::Mono).unwrap();
    let b = make(&rec, 48000, &plan, Mics::Mono).unwrap();
    assert_eq!(a, b);
    assert_eq!(a[0].trimmed(), b[0].trimmed());
    let bits = |t: &crate::Take| t.heard.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>();
    assert_eq!(bits(&a[0]), bits(&b[0]));
}

#[test]
fn a_hot_float_recording_is_read_as_it_is() {
    let plan = Plan::new(2.0, 3, 1.5, 48000).unwrap();
    let rate = 48000.0;
    let rec = record(&plan, rate, 1.0 + 25e-6, &[vec![room(rate, 3.0, 0.25, 8)]], None);
    let hot: Vec<Vec<f32>> = rec.iter().map(|c| c.iter().map(|v| v * 4.0).collect()).collect();
    assert!(hot[0].iter().any(|v| v.abs() > 1.0), "over full scale");
    let t = &make(&hot, 48000, &plan, Mics::Mono).unwrap()[0];
    assert!(t.sweeps.iter().all(|s| s.off.unwrap() < -60.0), "{:?}", t.sweeps);
}

/// A sweep that wasn't played finds nothing, or doesn't pass for the one that was.
#[test]
fn another_sweep_is_not_taken_for_the_one_played() {
    let played = Plan::new(2.0, 3, 1.5, 48000).unwrap();
    let other = Plan::new(3.0, 2, 2.0, 48000).unwrap();
    let rate = 48000.0;
    let rec = record(&played, rate, 1.0, &[vec![room(rate, 3.0, 0.25, 8)]], None);
    assert!(make(&rec, 48000, &other, Mics::Mono).unwrap_err().contains("no sweep found"));
}

/// The sweep as Warren plays it (10 s, 4 of them), recorded at 96 kHz in M-S. Slow, so only
/// with `FAMILY_SLOW` set.
#[test]
fn the_default_sweep_at_96k_in_m_s() {
    if std::env::var_os("FAMILY_SLOW").is_none() {
        eprintln!("skipped: FAMILY_SLOW isn't set");
        return;
    }
    let plan = Plan::new(Plan::SECS, Plan::COUNT, Plan::GAP, 48000).unwrap();
    let rate = 96000.0;
    let (m, s) = (room(rate, 3.0, 0.25, 11), room(rate, 3.0, 0.25, 12));
    let rec = record(&plan, rate, 1.0 + 18e-6, &[vec![m, s]], None);
    let clock = std::time::Instant::now();
    let takes = make(&rec, 96000, &plan, Mics::Ms(1.0)).unwrap();
    eprintln!("{:.1} s of recording made into an IR in {:?}", rec[0].len() as f64 / rate, clock.elapsed());
    assert_eq!(takes.len(), 1);
    assert!((takes[0].ppm.unwrap() - 18.0).abs() < 0.1);
}
