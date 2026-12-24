//! The chorus' checks (`BRIEF-futz-modulation.md`, section 7), by hand until assay runs them (step M7).

use super::*;
use crate::parts;
use crate::testing::{RATES, Untold, chord, run, through, unit, voice};
use analyze_testkit::db;
use analyze_testkit::measure::{null, peak, rms, spectrum};
use analyze_testkit::rigs::{self, grid, same};
use analyze_testkit::signal::{noise, sine};
use std::f64::consts::PI;

impl rigs::Unit for Chorus {
    fn process(&mut self, x: &mut [f64]) {
        Chorus::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Chorus::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        self.readouts().gr_db
    }
}

fn set(id: &str, v: f64) -> Settings {
    let mut s = Settings::default();
    assert!(s.set_by_id(id, v), "{id}");
    s
}

/// The ends of every range, and some between.
fn every_way() -> Vec<Settings> {
    let d = Settings::default();
    vec![
        d,
        Settings { mix: 100.0, ..d },
        Settings { mix: 0.0, ..d },
        Settings { rate: 5.0, sweep: 0.010, base: 0.030, dark: 2_000.0, mix: 80.0, ..d },
        Settings { rate: 0.05, sweep: 0.010, base: 0.005, dark: 20_000.0, mix: 100.0, ..d },
        Settings { rate: 1.3, sweep: 0.0, base: 0.0077, dark: 3_333.0, mix: 33.0, ..d },
    ]
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("chorus", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    let solanas = Settings { on: true, rate: 0.47, sweep: 0.003, base: 0.015, dark: 7_000.0, mix: 50.0 };
    assert_eq!(s, solanas);
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        assert!(s.set_by_id(c.id, c.default));
    }
    assert!(!s.set_by_id("depth", 1.0) && s.get("depth").is_none());
    // As a recipe has them.
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!(read("sweep", "3 ms"), Ok(0.003));
    assert_eq!(read("base", "15 ms"), Ok(0.015));
    assert_eq!((read("rate", "0.47 Hz"), read("rate", "2 s")), (Ok(0.47), Ok(0.5)));
    assert_eq!(read("mix", "50 %"), Ok(50.0));
    assert!(read("sweep", "11 ms").is_err() && read("sweep", "3").is_err());
    let t = Settings { rate: 99.0, sweep: -1.0, base: 1.0, dark: 1.0, mix: f64::NAN, ..s }.held();
    assert_eq!((t.rate, t.sweep, t.base, t.dark, t.mix), (5.0, 0.0, 0.030, 2_000.0, 50.0));
}

/// At its defaults it gives what solana's part gives, handed the unit's places (Warren, 2026-12-24).
#[test]
fn at_its_defaults_its_solanas_part_to_the_bit() {
    for rate in RATES {
        let (l, r) = (voice(rate, 3.0), noise(3 * rate as usize, 0.5, 2));
        for seed in [0, 7] {
            let mut u = Chorus::new(f64::from(rate));
            u.seed(seed);
            let [a, b] = run(&mut u, &l, &r);
            // solana's own draw for where it starts.
            let mut lfo = Lfo::new(0.47, core_rng::draw(seed, 14, 0, 0), f64::from(rate));
            let mut part = parts::chorus::Chorus::new(f64::from(rate), 0.0);
            for n in 0..l.len() {
                let (x, y) = part.next_at(l[n], r[n], lfo.advance().place);
                assert!(same(&[a[n], b[n]], &[x, y]), "{rate}, seed {seed}, {n}");
            }
        }
    }
}

#[test]
fn out_and_no_mix_are_the_input_to_the_bit() {
    let x = voice(48_000, 1.0);
    let far = every_way()[3];
    for s in [Settings { on: false, ..far }, Settings { mix: 0.0, ..far }] {
        let [l, r] = through::<Chorus>(48_000, &s, &x);
        assert!(same(&x, &l) && same(&x, &r), "{s:?}");
    }
}

#[test]
fn nothing_in_is_nothing_out() {
    for s in every_way() {
        let mut x = vec![0.0; 48_000];
        assert!(through::<Chorus>(48_000, &s, &x).iter().flatten().all(|v| *v == 0.0), "{s:?}");
        x[..4_800].copy_from_slice(&noise(4_800, 1.0, 3));
        let y = through::<Chorus>(48_000, &s, &x);
        assert!(y.iter().all(|y| y[24_000..].iter().all(|v| *v == 0.0)), "after a sound, {s:?}");
    }
}

/// How far a sweep of `a` seconds at `hz` takes the pitch, lowest to highest, cents: a delay moving at `d`
/// seconds a second shifts it by `1 − d`.
fn cents(hz: f64, a: f64) -> f64 {
    let d = 2.0 * PI * hz * a;
    1200.0 * (libm::log2(1.0 + d) - libm::log2(1.0 - d))
}

/// The copy alone, by assay's pitch track: at the defaults 0.47 Hz, and 15.27 cents up and 15.40 down.
#[test]
fn the_pitch_goes_where_the_sweep_says() {
    assert!((1200.0 * libm::log2(1.0 + 2.0 * PI * 0.47 * 0.003) - 15.27).abs() < 0.01);
    for (rate, s) in [
        (44_100, Settings::default()),
        (48_000, Settings::default()),
        (96_000, Settings::default()),
        (48_000, Settings { rate: 2.0, sweep: 0.001, ..Settings::default() }),
        (48_000, Settings { rate: 5.0, sweep: 0.0005, base: 0.005, ..Settings::default() }),
    ] {
        let text = format!(
            r#"
            schema = 1
            name = "chorus"
            rate = {rate}
            [[check]]
            measure = "vibrato_rate"
            secs = 8
            expect = {{ value = {}, tol_pct = 1 }}
            [[check]]
            measure = "vibrato_depth"
            secs = 8
            expect = {{ value = {}, tol_pct = 2 }}
            "#,
            s.rate,
            cents(s.rate, s.sweep)
        );
        let plan = analyze_probe::Plan::from_toml(&text).unwrap();
        let report = analyze_probe::run(&plan, || unit::<Chorus>(rate, &Settings { mix: 100.0, ..s }));
        for o in &report.outcomes {
            println!("{rate}, {} Hz, {} s: {}", s.rate, s.sweep, o.line());
        }
        report.must_pass();
    }
}

/// The two sides go opposite ways about the base, by the sweep.
#[test]
fn the_sides_are_opposed() {
    let mut u = Chorus::new(48_000.0);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for _ in 0..3 * 750 {
        u.process2(&mut [0.0; 64], &mut [0.0; 64]);
        let [l, r] = u.readouts().delay_ms;
        assert!((l + r - 30.0).abs() < 1e-9, "{l} {r}");
        (lo, hi) = (lo.min(l), hi.max(l));
    }
    assert!((lo - 12.0).abs() < 1e-3 && (hi - 18.0).abs() < 1e-3, "{lo} to {hi}");
}

/// Asked to sweep further than its base, it stops a sample short of the sound, and still as a sine.
#[test]
fn the_sweep_is_held_to_the_base() {
    let mut u = unit::<Chorus>(48_000, &Settings { sweep: 0.010, base: 0.005, ..Settings::default() });
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for _ in 0..3 * 48_000 {
        u.process2(&mut [0.0], &mut [0.0]);
        for d in u.copies.delays {
            (lo, hi) = (lo.min(d), hi.max(d));
        }
    }
    assert!((lo - 1.0).abs() < 1e-6 && (hi - 479.0).abs() < 1e-6, "{lo} to {hi}");
}

#[test]
fn it_is_wide_and_no_louder() {
    for rate in RATES {
        let x = chord(rate, 6);
        let from = rate as usize;
        let was = rms(&x[from..]);
        for mix in [25.0, 50.0, 75.0, 100.0] {
            let [l, r] = through::<Chorus>(rate, &set("mix", mix), &x);
            let apart: Vec<f64> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
            let by = [&l, &r].map(|y| db(rms(&y[from..]) / was));
            println!("{rate}, mix {mix}: {by:+.2?} dB, apart {:.2}", rms(&apart[from..]) / was);
            assert!(by.iter().all(|b| b.abs() < 2.0), "{rate}, mix {mix}: {by:?}");
            assert!(rms(&apart[from..]) > 0.2 * was, "{rate}, mix {mix}: not wide");
        }
    }
}

/// What a read that moves leaves beside a tone, the copy alone: each `most` is 3 dB over what was measured
/// (2026-12-24). It's least where there's most to hear. The sweep's own lines keep within its pitch.
#[test]
fn what_the_moving_read_adds() {
    for (rate, hz, dark, most) in [
        (44_100, 1_000, 7_000.0, -129.0),
        (48_000, 1_000, 7_000.0, -133.0),
        (96_000, 1_000, 7_000.0, -158.3),
        (48_000, 5_000, 7_000.0, -78.6),
        (48_000, 10_000, 7_000.0, -61.6),
        (48_000, 10_000, 20_000.0, -53.2),
    ] {
        // Half a hertz, so two seconds are one sweep and a whole number of the tone.
        let n = 2 * rate as usize;
        let s = Settings { rate: 0.5, dark, mix: 100.0, ..Settings::default() };
        let y = through::<Chorus>(rate, &s, &sine(f64::from(hz), 0.5, 2 * n, rate))[0].split_off(n);
        let own = 2 * (f64::from(hz) * 2.0 * PI * 0.5 * 0.003) as usize + 40;
        let lines = spectrum(&y);
        let tone = 2 * hz as usize;
        let beside = lines.iter().enumerate().filter(|(k, _)| k.abs_diff(tone) > own);
        let (at, worst) = beside.fold((0, 0.0f64), |(i, m), (k, v)| if *v > m { (k, *v) } else { (i, m) });
        let worst = db(worst / 0.5);
        println!("{rate}, {hz} Hz, dark {dark}: {worst:.1} dB against the tone, at {} Hz", at / 2);
        assert!(worst < most, "{rate}, {hz}: {worst}");
    }
}

#[test]
fn its_facts_hold() {
    let f = Chorus::new(48_000.0).facts();
    assert_eq!((f.channels, f.latency, f.mark), (Channels::Two, 0, Mark::Off));
    assert_eq!(
        unit::<Chorus>(48_000, &Settings { on: false, ..Settings::default() }).facts(),
        Facts::THROUGH
    );
    for rate in RATES {
        for s in every_way() {
            analyze_probe::facts_hold(|| unit::<Chorus>(rate, &s), rate)
                .unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
        }
    }
    let untold = || Untold(unit::<Chorus>(48_000, &Settings::default()));
    let found = analyze_probe::facts_hold(untold, 48_000).unwrap_err();
    assert!(found.starts_with("a part begun"), "{found}");
}

#[test]
fn the_seed_is_where_it_starts() {
    let x = voice(48_000, 0.5);
    let by = |seed| {
        let mut u = Chorus::new(48_000.0);
        u.seed(seed);
        run(&mut u, &x, &x)[0].clone()
    };
    assert!(same(&by(1), &by(1)) && !same(&by(1), &by(2)));
    assert!(same(&by(0), &through::<Chorus>(48_000, &Settings::default(), &x)[0]));
}

#[test]
fn one_channel_is_the_left() {
    let (l, r) = (voice(48_000, 1.0), noise(48_000, 0.5, 2));
    for s in every_way() {
        let mut one = l.clone();
        unit::<Chorus>(48_000, &s).process(&mut one);
        assert!(same(&one, &run(&mut unit::<Chorus>(48_000, &s), &l, &r)[0]));
    }
}

#[test]
fn the_same_bits_at_any_block_size() {
    for rate in RATES {
        let (l, r) = (voice(rate, 1.0), noise(rate as usize, 0.8, 2));
        let ways = every_way();
        let apply = |u: &mut Chorus, at: usize| {
            if at.is_multiple_of(1024) {
                let i = at / 1024;
                u.set(&Settings { on: i % 7 != 3, ..ways[i / 2 % ways.len()] });
            }
        };
        rigs::blocks(|| Chorus::new(f64::from(rate)), apply, &l, &r);
    }
}

#[test]
fn every_output_is_finite() {
    for rate in RATES {
        for s in [every_way()[3], every_way()[4]] {
            rigs::finite(|| unit::<Chorus>(rate, &s), rate);
        }
    }
}

#[test]
fn a_tail_to_silence_takes_no_longer() {
    rigs::tail(&mut Chorus::new(48_000.0), &voice(48_000, 1.0), 48_000);
}

fn held_key(rate: u32, id: &str, path: &[f64]) {
    let put = |u: &mut Chorus, v: f64| {
        let mut s = u.settings();
        assert!(s.set_by_id(id, v));
        u.set(&s);
    };
    let after = |u: &Chorus, last: f64| {
        assert_eq!(u.settings().get(id), Some(last));
        assert!(u.settled() || matches!(id, "sweep" | "base"), "{id}");
    };
    // Half and half is louder than either where the sound and its copy fall in step.
    let between: &[f64] = if id == "mix" { &[50.0] } else { &[] };
    rigs::held_key_between(|| Chorus::new(f64::from(rate)), put, after, rate, path, between, id);
}

#[test]
fn a_held_key_glides() {
    std::thread::scope(|scope| {
        for rate in RATES {
            scope.spawn(move || {
                for c in controls() {
                    let path = if c.id == "in" { vec![0.0, 1.0] } else { grid(controls(), c.id) };
                    held_key(rate, c.id, &path);
                }
            });
        }
    });
}

/// A control moved while it sounds ends where it would have been all along, but for the rate, which leaves
/// the sweep somewhere else.
#[test]
fn a_moved_control_ends_where_it_would_have_started() {
    let (rate, at) = (48_000, 12_000);
    let x = noise(2 * rate as usize, 0.5, 8);
    for (id, v) in [("sweep", 0.007), ("base", 0.022), ("dark", 2_500.0), ("mix", 90.0), ("in", 0.0)] {
        let s = set(id, v);
        let want = through::<Chorus>(rate, &s, &x);
        let mut u = Chorus::new(f64::from(rate));
        let [mut l, mut r] = run(&mut u, &x[..at], &x[..at]);
        u.set(&s);
        assert!(!u.settled());
        let [a, b] = run(&mut u, &x[at..], &x[at..]);
        assert!(u.settled());
        l.extend(a);
        r.extend(b);
        let from = at + 24_000 + 2_000;
        let off = null(&l[from..], &want[0][from..]).max(null(&r[from..], &want[1][from..]));
        assert!(off < 1e-12, "{id}: {off:e}");
    }
}

#[test]
fn it_reads_out_what_it_does() {
    let mut u = Chorus::new(48_000.0);
    let (mut l, mut r) = (sine(997.0, 0.5, 1024, 48_000), vec![0.0; 1024]);
    u.process2(&mut l, &mut r);
    let o = u.readouts();
    assert!((o.in_peak_db + 6.02).abs() < 0.01 && o.gr_db == 0.0);
    assert_eq!(o.out_peak_db, db(peak(&l).max(peak(&r))));
    let want = start(0, CHORUS_START) + 1023.0 * 0.47 / 48_000.0;
    assert!((o.phase - want.fract()).abs() < 1e-12, "{}", o.phase);
}
