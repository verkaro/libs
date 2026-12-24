//! Step S10's checks of the stage (`BRIEF-lunchbox-libs.md`).

use std::f64::consts::PI;

use super::*;
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::noise;
use dsp_control::Channels;

const RATES: [u32; 3] = [44_100, 48_000, 96_000];

impl rigs::Unit for Filter {
    fn process(&mut self, x: &mut [f64]) {
        Filter::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Filter::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

fn unit(rate: u32, s: &Settings) -> Filter {
    let mut u = Filter::new(f64::from(rate));
    u.set(s);
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("ladder", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        let v = c.clamp(f64::MAX);
        assert!(s.set_by_id(c.id, f64::MAX) && s.get(c.id) == Some(v), "{}", c.id);
    }
    assert!(!s.set_by_id("freq", 1.0));
}

/// Each of `moves` for 1,024 samples in turn, at any size of block; and out, the input.
fn any_block(moves: &[Settings]) {
    let (l, r) = (noise(16_384, 1.0, 1), noise(16_384, 1.0, 2));
    let apply = |u: &mut Filter, at: usize| {
        if at.is_multiple_of(1024) {
            u.set(&moves[at / 1024 % moves.len()]);
        }
    };
    rigs::blocks(|| Filter::new(48_000.0), apply, &l, &r);
    let mut y = l.clone();
    unit(48_000, &Settings { on: false, ..moves[0] }).process(&mut y);
    assert!(same(&y, &l), "out, it's the input");
}

fn held(base: &Settings, id: &str, path: &[f64], between: &[f64]) {
    let at = |v| {
        let mut s = *base;
        assert!(s.set_by_id(id, v));
        s
    };
    let after = |u: &Filter, v: f64| assert!(u.settled() && u.settings() == at(v), "{id}");
    rigs::held_key_between(|| unit(48_000, base), |u, v| u.set(&at(v)), after, 48_000, path, between, id);
}

/// Held to its facts at a rate, and printed.
fn facts(rate: u32, s: &Settings) -> Facts {
    let f = unit(rate, s).facts();
    println!("{rate}: {s:?}: {f:?}");
    analyze_probe::facts_hold(|| unit(rate, s), rate).unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
    f
}

fn with(cutoff: f64, resonance: f64, drive: f64) -> Settings {
    Settings { on: true, cutoff, resonance, drive }
}

#[test]
fn it_gives_the_parts_own_bits() {
    let x = noise(20_000, 1.0, 5);
    for rate in RATES {
        for (cutoff, resonance, drive) in
            [(80.0f64, 0.0f64, 0.0f64), (1_000.0, 2.5, 12.0), (20_000.0, 3.9, -24.0)]
        {
            let (g, push) = (coef(cutoff, f64::from(rate), 0.0), db_to_gain(drive));
            let mut ladder = Ladder::new();
            let want: Vec<f64> = x.iter().map(|v| ladder.run(v * push, g, resonance) / push).collect();
            let mut y = x.clone();
            unit(rate, &with(cutoff, resonance, drive)).process(&mut y);
            assert!(same(&y, &want), "{cutoff}, {resonance}, {drive} at {rate}");
        }
    }
}

#[test]
fn any_size_of_block_is_the_same() {
    let last = with(60.0, 0.0, -12.0);
    any_block(&[with(300.0, 3.0, 6.0), with(5_000.0, 1.0, 24.0), Settings { on: false, ..last }, last]);
}

#[test]
fn its_facts_hold() {
    let out = Settings { on: false, ..Settings::default() };
    assert_eq!(unit(48_000, &out).facts(), Facts::THROUGH);
    let f = facts(48_000, &Settings::default());
    assert_eq!((f.channels, f.latency, f.memory), (Channels::Either, 0, Memory::FromStart));
    assert_eq!((f.mark, f.aliasing, f.live_safe), (Mark::Off, Aliasing::Fault, true));
    for (rate, cutoff, resonance, drive) in [
        (44_100, 50.0, 0.0, 24.0),
        (48_000, 200.0, 0.0, 12.0),
        (48_000, 200.0, 3.9, -24.0),
        (48_000, 1_000.0, 1.0, 24.0),
        (48_000, 20_000.0, 0.0, 12.0),
        (48_000, 20_000.0, 1.0, 24.0),
        (48_000, 20_000.0, 3.0, 0.0),
        (48_000, 20_000.0, 3.9, 24.0),
        (48_000, 9_600.0, 3.9, 0.0),
        (96_000, 20_000.0, 1.0, 0.0),
        (96_000, 8_000.0, 3.5, 24.0),
    ] {
        facts(rate, &with(cutoff, resonance, drive));
    }
}

/// What holds a ladder full, a steady level and slow squares and its own cutoff, against its tail.
#[test]
fn nothing_outlasts_its_tail() {
    let rate = 48_000;
    let n = rate as usize / 2;
    let mut nearest = 0.0f64;
    for cutoff in [50.0, 500.0, 5_000.0, 14_400.0] {
        for resonance in [0.0, 0.2, 1.0, 3.0, 3.9] {
            for drive in [-24.0, 0.0, 6.0, 12.0, 18.0, 24.0] {
                let s = with(cutoff, resonance, drive);
                let tail = unit(rate, &s).facts().tail;
                if tail > 3 * n {
                    continue;
                }
                let square = |k: usize| if (k / 800).is_multiple_of(2) { 1.0 } else { -1.0 };
                let own = |k: usize| libm::sin(2.0 * PI * cutoff * k as f64 / f64::from(rate));
                let hiss = noise(n, 1.0, 3);
                let hiss = |k: usize| hiss[k];
                for sound in [&(|_| 1.0) as &dyn Fn(usize) -> f64, &square, &own, &hiss] {
                    let mut y: Vec<f64> = (0..n).map(sound).collect();
                    y.resize(n + tail + 1_000, 0.0);
                    unit(rate, &s).process(&mut y);
                    let most = y[..n].iter().fold(1.0f64, |m, v| m.max(v.abs()));
                    let ends = y.iter().rposition(|v| v.abs() > 1e-3 * most).map_or(0, |k| k + 1);
                    nearest = nearest.max(ends.saturating_sub(n) as f64 / tail as f64);
                    assert!(ends <= n + tail, "{s:?}: {} samples, and it says {tail}", ends - n);
                }
            }
        }
    }
    println!("the longest was {nearest:.2} of what it said");
    assert!(nearest > 0.7, "it says far more than it needs: {nearest}");
}

/// However it's left, by noise at any level, it dies away: every cutoff from a tenth of the rate up, with all
/// the resonance. It caught up there while the part took one Newton step a sample (2026-12-23).
#[test]
fn it_never_sings_by_itself() {
    let rate = 48_000;
    for part in (10..=30).map(|p| 0.01 * f64::from(p)) {
        for seed in 0..40 {
            let drive = [-24.0, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0, 24.0][seed as usize % 8];
            // Long enough for the slowest here, at the lowest cutoff, to be 60 dB down.
            let mut y = noise(800, 1.0, seed);
            y.resize(6_864, 0.0);
            unit(rate, &with(part * f64::from(rate), 3.9, drive)).process(&mut y);
            let left = y[6_800..].iter().fold(0.0f64, |m, v| m.max(v.abs()));
            assert!(left < 1e-3, "at {part} of the rate, driven {drive} dB: {left}");
        }
    }
}

#[test]
fn every_output_is_finite() {
    for (rate, s) in [
        (44_100, with(20_000.0, 3.9, 24.0)),
        (48_000, with(100.0, 3.9, 24.0)),
        (96_000, with(20_000.0, 3.9, -24.0)),
        (8_000, with(20_000.0, 3.9, 0.0)),
    ] {
        rigs::finite(|| unit(rate, &s), rate);
    }
}

#[test]
fn a_held_key_glides() {
    let base = with(1_500.0, 1.0, 0.0);
    held(&base, "in", &[0.0, 1.0], &[]);
    for id in ["cutoff", "drive", "resonance"] {
        let path: Vec<f64> =
            rigs::grid(controls(), id).into_iter().filter(|v| id != "resonance" || *v <= 3.0).collect();
        // The loudest place on the way is where the cutoff or its peak meets the tone, and the brightest is partway up
        // the drive.
        let between: Vec<f64> = match id {
            "cutoff" => vec![700.0, 1_000.0, 1_200.0, 1_400.0],
            "drive" => (-7..8).map(|k| 3.0 * f64::from(k)).collect(),
            _ => (0..12).map(|k| 0.25 * f64::from(k)).collect(),
        };
        held(&base, id, &path, &between);
    }
}

/// Past what `most` says, a cutoff does nothing more: the same bits. A little under it, it does.
#[test]
fn the_cutoff_stops_where_it_says() {
    use dsp_control::Stage;
    let x = noise(4_096, 0.3, 5);
    // Slow enough that both filters stop short of their 20 kHz.
    for rate in [32_000, 44_100, 48_000] {
        let most = <Filter as Stage>::most(f64::from(rate), "cutoff").unwrap();
        let at = |cutoff: f64| {
            let mut y = x.clone();
            unit(rate, &Settings { cutoff, ..Settings::default() }).process(&mut y);
            y
        };
        assert!(most < 20_000.0);
        assert!(same(&at(most), &at(20_000.0)), "{rate}");
        assert!(!same(&at(most), &at(0.99 * most)), "{rate}");
    }
    assert_eq!(<Filter as Stage>::most(48_000.0, "in"), None);
}
