//! Short sounds whose moments are known, for a tool that places sounds in time: each comes with
//! the frame of every strike in it, so what a test finds can be held to what was put there.
//! Written for loot (2026-12-16; its brief, "The test sounds").
//!
//! - [`frame_count`]: each sample is its own frame's number, so an output says which frame of the
//!   sound it's playing. For renders only: it's a rising offset, nothing to send to a speaker.
//! - [`coin`], [`bell`], [`drawer`]: one strike, with something quieter before it.
//! - [`till`]: a ratchet's clicks, and then the bell that's the beat.
//! - [`ratchet`], [`switch`], [`two_strikes`]: more strikes than one.
//! - [`tear`]: noise that swells, with no strike in it at all.
//!
//! A strike starts at its frame to the sample: what's there isn't zero, and what's before it is
//! either zero or the sound's own quiet lead-in.

use std::f64::consts::{PI, TAU};

use crate::measure::peak;
use crate::signal::Rng;

/// The most frames a [`frame_count`] holds: past it a number isn't exact in 24 bits.
pub const MOST_FRAMES: usize = 1 << 23;

/// The peak each sound here is made to.
pub const PEAK: f64 = 0.5;

/// A sound, and the frame each of its strikes starts at, in order. None is a sound with no clear
/// start.
#[derive(Clone, Debug, PartialEq)]
pub struct Struck {
    pub sound: Vec<f64>,
    pub at: Vec<usize>,
}

/// `n` frames, each sample its own frame's number over 2²³: exact in 24-bit and in float.
/// [`frame_of`] reads it back.
pub fn frame_count(n: usize) -> Vec<f32> {
    assert!(n <= MOST_FRAMES, "{n} frames is more than 24 bits count");
    (0..n).map(|k| k as f32 / MOST_FRAMES as f32).collect()
}

/// The frame a [`frame_count`]'s sample says it is, or `None` if it's no whole frame's number.
pub fn frame_of(v: f64) -> Option<usize> {
    let k = v * MOST_FRAMES as f64;
    (k >= 0.0 && k.fract() == 0.0).then_some(k as usize)
}

fn frames(secs: f64, rate: u32) -> usize {
    (secs * rate as f64) as usize
}

/// Adds a strike at `at`: partials (Hz, level, the time each takes to fall by e), over a
/// millisecond's knock of noise that makes its first sample more than nothing.
fn strike(x: &mut [f64], at: usize, level: f64, partials: &[(f64, f64, f64)], rate: u32, r: &mut Rng) {
    for (k, v) in x[at..].iter_mut().enumerate() {
        let t = k as f64 / rate as f64;
        let knock = if k == 0 { 0.5 } else { 0.5 * r.uniform() * libm::exp(-t / 0.001) };
        let ring: f64 =
            partials.iter().map(|(hz, a, tau)| a * libm::exp(-t / tau) * libm::sin(TAU * hz * t)).sum();
        *v += level * (knock + ring);
    }
}

/// Adds quiet noise over `x`, swelling and falling away to nothing by its end.
fn handling(x: &mut [f64], level: f64, r: &mut Rng) {
    let n = x.len() as f64;
    for (k, v) in x.iter_mut().enumerate() {
        *v += level * libm::sin(PI * k as f64 / n) * r.uniform();
    }
}

fn scaled(mut x: Vec<f64>, at: Vec<usize>) -> Struck {
    let p = peak(&x);
    x.iter_mut().for_each(|v| *v *= PEAK / p);
    Struck { sound: x, at }
}

/// A coin put down: 120 ms of handling, some 40 dB under, and the strike, its partials gone in
/// half a second or so. The seed moves its pitch a little, so several aren't all one coin.
pub fn coin(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let at = frames(0.12, rate);
    let mut x = vec![0.0; frames(0.9, rate)];
    handling(&mut x[..at], 0.015, &mut r);
    let p = 1.0 + 0.06 * r.uniform();
    let partials = [(4100.0 * p, 1.0, 0.11), (6870.0 * p, 0.6, 0.08), (9930.0 * p, 0.35, 0.05)];
    strike(&mut x, at, 1.0, &partials, rate, &mut r);
    scaled(x, vec![at])
}

/// A till's bell, with nothing before it but 10 ms of silence: it rings for some three seconds.
pub fn bell(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let at = frames(0.01, rate);
    let mut x = vec![0.0; frames(3.0, rate)];
    strike(&mut x, at, 1.0, &BELL, rate, &mut r);
    scaled(x, vec![at])
}

const BELL: [(f64, f64, f64); 4] =
    [(2093.0, 1.0, 0.6), (2110.0, 0.5, 0.5), (5270.0, 0.5, 0.25), (8840.0, 0.2, 0.12)];

/// A till rung up: nine clicks of its ratchet, 45 ms apart and some 17 dB under, and then the
/// bell. The bell is the last of its strikes, and the beat.
pub fn till(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let mut at: Vec<usize> = (0..9).map(|k| frames(0.02 + 0.045 * k as f64, rate)).collect();
    let mut x = vec![0.0; frames(2.4, rate)];
    for &k in &at {
        strike(&mut x, k, 0.2, &[(3300.0, 1.0, 0.003)], rate, &mut r);
    }
    at.push(frames(0.48, rate));
    strike(&mut x, at[9], 1.0, &BELL, rate, &mut r);
    scaled(x, at)
}

/// A ratchet alone: twelve clicks alike, 60 ms apart, the first 5 ms in.
pub fn ratchet(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let at: Vec<usize> = (0..12).map(|k| frames(0.005 + 0.06 * k as f64, rate)).collect();
    let mut x = vec![0.0; frames(0.75, rate)];
    for &k in &at {
        strike(&mut x, k, 1.0, &[(2700.0, 1.0, 0.004), (5100.0, 0.5, 0.002)], rate, &mut r);
    }
    scaled(x, at)
}

/// A switch: down, and 70 ms later its spring back, 4 dB quieter.
pub fn switch(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let at = vec![frames(0.01, rate), frames(0.08, rate)];
    let mut x = vec![0.0; frames(0.25, rate)];
    strike(&mut x, at[0], 1.0, &[(1450.0, 1.0, 0.006), (3900.0, 0.6, 0.003)], rate, &mut r);
    strike(&mut x, at[1], 0.63, &[(1900.0, 1.0, 0.005), (4700.0, 0.6, 0.003)], rate, &mut r);
    scaled(x, at)
}

/// A drawer: 250 ms of it sliding, low and some 20 dB under, and the thump as it stops.
pub fn drawer(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let at = frames(0.25, rate);
    let mut x = vec![0.0; frames(0.8, rate)];
    // Its slide is noise with the top taken off, by one pole at about 600 Hz.
    let a = 1.0 - libm::exp(-TAU * 600.0 / rate as f64);
    let mut low = 0.0;
    for (k, v) in x[..at].iter_mut().enumerate() {
        low += a * (r.uniform() - low);
        *v = 0.4 * low * libm::sin(PI * k as f64 / at as f64);
    }
    strike(&mut x, at, 1.0, &[(92.0, 1.0, 0.09), (310.0, 0.5, 0.04), (2300.0, 0.25, 0.02)], rate, &mut r);
    scaled(x, vec![at])
}

/// Paper torn: noise that swells for 700 ms and falls away over 300. It has no strike, so its
/// list is empty: there's no right answer to where it starts.
pub fn tear(rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let (up, down) = (frames(0.7, rate), frames(0.3, rate));
    let x = (0..up + down)
        .map(|k| {
            let g = if k < up {
                0.5 - 0.5 * libm::cos(PI * k as f64 / up as f64)
            } else {
                0.5 + 0.5 * libm::cos(PI * (k - up) as f64 / down as f64)
            };
            g * r.uniform()
        })
        .collect();
    scaled(x, vec![])
}

/// Two strikes `apart` seconds from each other, the second `second_db` against the first, the
/// first 20 ms in.
pub fn two_strikes(apart: f64, second_db: f64, rate: u32, seed: u64) -> Struck {
    let mut r = Rng::new(seed);
    let first = frames(0.02, rate);
    let at = vec![first, first + frames(apart, rate)];
    let mut x = vec![0.0; at[1] + frames(0.4, rate)];
    let partials = [(1230.0, 1.0, 0.03), (3170.0, 0.5, 0.02)];
    strike(&mut x, at[0], 1.0, &partials, rate, &mut r);
    strike(&mut x, at[1], crate::level(second_db), &partials, rate, &mut r);
    scaled(x, at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    const RATES: [u32; 3] = [44_100, 48_000, 96_000];

    fn all(rate: u32) -> Vec<(&'static str, Struck)> {
        vec![
            ("coin", coin(rate, 1)),
            ("bell", bell(rate, 2)),
            ("till", till(rate, 3)),
            ("ratchet", ratchet(rate, 4)),
            ("switch", switch(rate, 5)),
            ("drawer", drawer(rate, 6)),
            ("tear", tear(rate, 7)),
            ("two strikes", two_strikes(0.06, 0.0, rate, 8)),
        ]
    }

    /// The level over 5 ms from `from`.
    fn rms(x: &[f64], from: usize, rate: u32) -> f64 {
        let w = &x[from..(from + rate as usize / 200).min(x.len())];
        (w.iter().map(|v| v * v).sum::<f64>() / w.len() as f64).sqrt()
    }

    #[test]
    fn a_frame_count_reads_back_to_the_frame_in_float_and_in_24_bits() {
        let x = frame_count(MOST_FRAMES);
        for (k, v) in x.iter().enumerate().step_by(997) {
            assert_eq!(frame_of(*v as f64), Some(k));
            // As a 24-bit file holds it.
            let held = (*v as f64 * 8_388_608.0) as i32;
            assert_eq!(held as usize, k);
        }
        assert_eq!(frame_of(x[1234] as f64 * 0.7), None);
        assert_eq!(frame_of(-x[5] as f64), None);
    }

    #[test]
    fn every_sound_peaks_where_it_says_and_is_the_same_every_time() {
        for rate in RATES {
            for ((name, a), (_, b)) in all(rate).into_iter().zip(all(rate)) {
                assert_eq!(a, b, "{name}");
                assert!((peak(&a.sound) - PEAK).abs() < 1e-12, "{name}");
                assert!(a.sound.iter().all(|v| v.is_finite()), "{name}");
            }
        }
        assert_ne!(coin(48_000, 1), coin(48_000, 9));
    }

    #[test]
    fn each_strike_rises_at_its_frame() {
        for rate in RATES {
            for (name, s) in all(rate) {
                assert!(s.at.is_sorted(), "{name}");
                for &at in &s.at {
                    assert!(s.sound[at] != 0.0, "{name}: nothing at {at}");
                    let before = rms(&s.sound, at - rate as usize / 200, rate);
                    let rise = db(rms(&s.sound, at, rate) / before.max(1e-9));
                    assert!(rise > 10.0, "{name}: {rise:.1} dB at {at}");
                }
            }
        }
    }

    #[test]
    fn what_comes_before_the_beat_is_as_far_under_it_as_is_said() {
        let rate = 48_000;
        let under = |s: &Struck, beat: usize| {
            let before = peak(&s.sound[..beat]);
            db(before / peak(&s.sound[beat..]))
        };
        let c = coin(rate, 1);
        assert!((-45.0..-35.0).contains(&under(&c, c.at[0])), "{}", under(&c, c.at[0]));
        let t = till(rate, 1);
        assert!((-20.0..-15.0).contains(&under(&t, t.at[9])), "{}", under(&t, t.at[9]));
        let d = drawer(rate, 1);
        assert!((-24.0..-16.0).contains(&under(&d, d.at[0])), "{}", under(&d, d.at[0]));
    }

    #[test]
    fn a_tear_has_no_strike_in_it() {
        for rate in RATES {
            let s = tear(rate, 7);
            assert!(s.at.is_empty());
            // Past its first moments, no 5 ms is much over the one before.
            let w = rate as usize / 200;
            for k in (w * 20..s.sound.len() - 2 * w).step_by(w) {
                let rise = db(rms(&s.sound, k + w, rate) / rms(&s.sound, k, rate).max(1e-4));
                assert!(rise < 4.0, "{rise:.1} dB at {k}");
            }
        }
    }

    #[test]
    fn two_strikes_are_as_far_apart_and_as_different_as_asked() {
        let s = two_strikes(0.08, 6.0, 48_000, 1);
        assert_eq!(s.at[1] - s.at[0], 3840);
        let d = db(rms(&s.sound, s.at[1], 48_000) / rms(&s.sound, s.at[0], 48_000));
        assert!((d - 6.0).abs() < 1.5, "{d:.1} dB");
    }
}
