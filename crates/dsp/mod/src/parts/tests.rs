//! What solana's own tests don't hold once these are here: its goldens and its tests of the lines are in
//! its `tests/sound.rs`.

use super::bbd::{BUCKETS, Bbd, Chain, overload};
use super::chorus::{self, Chorus};
use super::ensemble::{BASE_SECS, Ensemble, FAST_HZ, LINES, SLOW_HZ};
use dsp_control::lfo::Counted;

/// A click comes out its delay later, whatever the clock, more than one tick a sample too (solana's).
#[test]
fn a_chain_delays_by_its_buckets_over_its_clock() {
    for delay in [100.0f64, 256.0, 441.0, 1_000.0] {
        let mut chain = Chain { buckets: [0.0; BUCKETS], at: 0, held: 0.0, phase: 0.0 };
        let ticks = BUCKETS as f64 / delay;
        let (mut was, mut weight, mut centre) = (0.0, 0.0, 0.0);
        for n in 0..4_000 {
            // A click wider than a tick, so no clock can miss it.
            let now = if (40..72).contains(&n) { 1.0 } else { 0.0 };
            let out = chain.next(was, now, ticks);
            was = now;
            weight += out;
            centre += out * n as f64;
        }
        let late = centre / weight - 55.5;
        assert!((late - delay).abs() < 1.0 + 1.5 / ticks, "{late} for {delay}");
    }
}

/// solana's.
#[test]
fn nothing_in_is_nothing_out() {
    assert_eq!(overload(0.0), 0.0);
    let mut bbd = Bbd::new(48_000.0);
    for n in 0..200_000 {
        let dry = if n < 1_000 { 0.5 } else { 0.0 };
        let (l, r) = bbd.next(dry, [460.0, 480.0, 500.0]);
        assert!(n < 100_000 || (l == 0.0 && r == 0.0), "{n}: {l} {r}");
    }
}

/// solana's overload as it had it (13dd17e), before it was `dsp-drive`'s.
#[test]
fn the_overload_is_solanas_to_the_bit() {
    let (drive, bias) = (0.6f64, 0.2f64);
    for k in -40_000..=40_000 {
        let x = f64::from(k) * 1e-4;
        let rest = libm::tanh(drive * bias);
        let was = (libm::tanh(drive * (x + bias)) - rest) / (drive * (1.0 - rest * rest));
        assert_eq!(overload(x).to_bits(), was.to_bits(), "{x}");
    }
}

/// What solana calls is the body, handed the places its own LFOs count.
#[test]
fn a_part_is_its_body_on_the_counted_places() {
    let x = crate::testing::voice(48_000, 3.0);
    let rate = 48_000.0;
    let (mut own, mut handed) = (Chorus::new(rate, 0.3), Chorus::new(rate, 0.9));
    let mut lfo = Counted::new(chorus::HZ, 0.3, rate);
    for &v in &x {
        assert_eq!(own.next(v, -v), handed.next_at(v, -v, lfo.advance()));
    }
    let (mut own, mut handed) = (Ensemble::new(rate, 1.0, 0.1, 0.7), Ensemble::new(rate, 1.0, 0.5, 0.5));
    let (mut slow, mut fast) = (Counted::new(SLOW_HZ, 0.1, rate), Counted::new(FAST_HZ, 0.7, rate));
    for &v in &x {
        assert_eq!(own.next(v), handed.next_at(v, slow.advance(), fast.advance()));
        assert_eq!(own.delays(), handed.delays());
    }
}

/// Three a third of a cycle apart are always as far one way as the other, together.
#[test]
fn the_lines_balance_about_their_base() {
    let mut e = Ensemble::new(48_000.0, 2.0, 0.1, 0.7);
    let (mut lo, mut hi) = (f64::MAX, f64::MIN);
    for _ in 0..96_000 {
        e.next(0.0);
        let d = e.delays();
        assert!((d.iter().sum::<f64>() / LINES as f64 - BASE_SECS * 48_000.0).abs() < 1e-9);
        (lo, hi) = d.iter().fold((lo, hi), |(lo, hi), d| (lo.min(*d), hi.max(*d)));
    }
    assert!((278.0..290.0).contains(&lo) && (670.0..682.0).contains(&hi), "{lo} to {hi}");
}
