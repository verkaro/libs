//! Where a sound strikes. [`onsets`] finds every place it jumps up out of what came before, to
//! the frame; [`beat`] guesses which of them is the moment the ear takes as the sound's place in a
//! rhythm, and says so when it can't tell. Written for loot's BEAT (2026-12-16), whose guess is
//! always there to be moved by ear.
//!
//! **An onset** is where the 10 ms that follow are well over the 10 ms before: 6 dB at least, at
//! the place where that rise is greatest within 10 ms either way. A click shorter than that is
//! all in the window from well before it, so of places that rise alike (within half a dB) it's the
//! last, where the click is.
//!
//! **The beat** is the first *strong* onset: one whose next 30 ms are within 12 dB of the loudest
//! 30 ms in the sound. So a coin's handling and a till's ratchet are passed over for the strike
//! and the bell, and of two strikes alike it's the first. 30 ms, since a click that's over at once
//! is heard as less than a ring that peaks no higher.
//!
//! **It isn't sure** when the strong part has no onset of 10 dB or more: noise that swells has no
//! start to find. The guess is then where the sound first gets strong, and [`Beat::doubt`] says
//! why.

use core_units::{db_to_power, power_to_db};

/// The windows before and after a place whose levels are compared, in seconds.
const RISE: f64 = 0.010;
/// The window a strike's strength is judged over, in seconds.
const STRENGTH: f64 = 0.030;
/// The least rise that's an onset, in dB.
const LEAST: f64 = 6.0;
/// Rises this near the greatest are as great, in dB.
const ALIKE: f64 = 0.5;
/// The least rise the beat is sure of, in dB.
const SURE: f64 = 10.0;
/// How far under the loudest a strong onset can be, in dB.
const STRONG: f64 = 12.0;
/// What's under the loudest by this much is taken as silence, in dB.
const FLOOR: f64 = 60.0;

/// A place where a sound jumps up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Onset {
    /// The frame it starts at.
    pub at: usize,
    /// How far it rises over what came before, in dB: 60 or so out of silence.
    pub rise_db: f64,
    /// The level of the 30 ms from it, against the loudest 30 ms in the sound, in dB.
    pub level_db: f64,
}

impl Onset {
    /// Whether it's near enough the loudest to be the beat.
    pub fn strong(&self) -> bool {
        self.level_db >= -STRONG
    }
}

/// A guess at a sound's beat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beat {
    /// The frame it's at.
    pub at: usize,
    /// Why it isn't sure, or `None` when it is.
    pub doubt: Option<Doubt>,
}

/// Why a guess isn't sure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubt {
    /// There's nothing in it.
    Silent,
    /// It gets loud with no clear start.
    Swells,
}

impl std::fmt::Display for Doubt {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(match self {
            Doubt::Silent => "it's silent",
            Doubt::Swells => "it swells, with no clear start",
        })
    }
}

/// A sound's power, summed from its start, so any window's is one subtraction.
struct Power {
    sum: Vec<f64>,
    /// The windows in frames.
    rise: usize,
    strength: usize,
    /// The loudest 30 ms.
    most: f64,
}

impl Power {
    fn new(channels: &[Vec<f32>], rate: u32) -> Power {
        let n = channels.iter().map(Vec::len).min().unwrap_or(0);
        let mut sum = Vec::with_capacity(n + 1);
        let mut s = 0.0;
        sum.push(s);
        for k in 0..n {
            s += channels.iter().map(|c| c[k] as f64 * c[k] as f64).sum::<f64>();
            sum.push(s);
        }
        let window = |secs: f64| ((secs * rate as f64) as usize).max(1);
        let mut p = Power { sum, rise: window(RISE), strength: window(STRENGTH), most: 0.0 };
        p.most = (0..n).map(|k| p.from(k, p.strength)).fold(0.0, f64::max);
        p
    }

    fn frames(&self) -> usize {
        self.sum.len() - 1
    }

    /// The mean power of the `w` frames from `k`, what's past the end being silence.
    fn from(&self, k: usize, w: usize) -> f64 {
        (self.sum[(k + w).min(self.frames())] - self.sum[k]) / w as f64
    }

    /// The mean power of the `w` frames before `k`, what's before the start being silence.
    fn before(&self, k: usize, w: usize) -> f64 {
        (self.sum[k] - self.sum[k.saturating_sub(w)]) / w as f64
    }

    /// The rise at `k`, as a ratio of powers; `floor` is what's taken as silence.
    fn rise(&self, k: usize, floor: f64) -> f64 {
        (self.from(k, self.rise) + floor) / (self.before(k, self.rise) + floor)
    }

    /// The level from `k`, in dB of the loudest.
    fn level(&self, k: usize) -> f64 {
        power_to_db(self.from(k, self.strength) / self.most)
    }

    fn onsets(&self) -> Vec<Onset> {
        let mut found: Vec<Onset> = vec![];
        if self.most == 0.0 {
            return found;
        }
        let (floor, least) = (self.most * db_to_power(-FLOOR), db_to_power(LEAST));
        for at in 0..self.frames() {
            let rise = self.rise(at, floor);
            if rise < least {
                continue;
            }
            let rise_db = power_to_db(rise);
            let here = Onset { at, rise_db, level_db: self.level(at) };
            match found.last_mut() {
                // Within the window of the last: the same onset, at whichever rises more.
                Some(last) if at - last.at <= self.rise => {
                    if rise_db > last.rise_db - ALIKE {
                        *last = Onset { rise_db: rise_db.max(last.rise_db), ..here };
                    }
                }
                _ => found.push(here),
            }
        }
        // Near silence anything's a rise: what's under the floor isn't a strike.
        found.retain(|o| o.level_db > -FLOOR);
        found
    }
}

/// Every onset in a sound, in order. Its channels are heard together; the shortest says how long
/// it is.
pub fn onsets(channels: &[Vec<f32>], rate: u32) -> Vec<Onset> {
    Power::new(channels, rate).onsets()
}

/// A guess at the frame a sound's beat is at: its first strong onset.
pub fn beat(channels: &[Vec<f32>], rate: u32) -> Beat {
    let p = Power::new(channels, rate);
    if p.most == 0.0 {
        return Beat { at: 0, doubt: Some(Doubt::Silent) };
    }
    match p.onsets().iter().find(|o| o.strong() && o.rise_db >= SURE) {
        Some(o) => Beat { at: o.at, doubt: None },
        None => {
            let strong = p.most * db_to_power(-STRONG);
            let at = (0..p.frames()).find(|&k| p.from(k, p.strength) >= strong).unwrap_or(0);
            Beat { at, doubt: Some(Doubt::Swells) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use analyze_testkit::strikes::{self, Struck};

    const RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];
    /// How far off a strike's frame a guess may be: half a millisecond, far under what's heard.
    const OFF: f64 = 0.0005;

    fn sound(s: &Struck) -> Vec<Vec<f32>> {
        vec![s.sound.iter().map(|v| *v as f32).collect()]
    }

    fn near(at: usize, want: usize, rate: u32) -> bool {
        at.abs_diff(want) as f64 <= OFF * rate as f64
    }

    #[track_caller]
    fn sure_at(name: &str, s: &Struck, want: usize, rate: u32) {
        let b = beat(&sound(s), rate);
        assert_eq!(b.doubt, None, "{name} at {rate}");
        assert!(near(b.at, want, rate), "{name} at {rate}: {} for {want}", b.at);
    }

    #[test]
    fn one_strike_is_found_past_what_comes_before_it() {
        for rate in RATES {
            for seed in 0..4 {
                for (name, s) in [
                    ("coin", strikes::coin(rate, seed)),
                    ("bell", strikes::bell(rate, seed)),
                    ("drawer", strikes::drawer(rate, seed)),
                ] {
                    sure_at(name, &s, s.at[0], rate);
                }
            }
        }
    }

    #[test]
    fn a_click_however_short_is_found_where_it_is() {
        for rate in RATES {
            for len in [1, rate as usize / 4000, rate as usize / 500] {
                let mut x = vec![0.0; rate as usize / 2];
                let at = rate as usize / 5;
                x[at..at + len].fill(0.5);
                let b = beat(&[x], rate);
                assert!(b.doubt.is_none() && near(b.at, at, rate), "{len} at {rate}: {b:?} for {at}");
            }
        }
    }

    #[test]
    fn a_tills_beat_is_its_bell_and_not_its_ratchet() {
        for rate in RATES {
            for seed in 0..4 {
                let s = strikes::till(rate, seed);
                sure_at("till", &s, s.at[9], rate);
            }
        }
    }

    #[test]
    fn every_click_of_a_till_is_still_an_onset() {
        let s = strikes::till(48_000, 1);
        let found = onsets(&sound(&s), 48_000);
        assert_eq!(found.len(), s.at.len(), "{found:?}");
        for (o, want) in found.iter().zip(&s.at) {
            assert!(near(o.at, *want, 48_000), "{} for {want}", o.at);
        }
        assert_eq!(found.iter().filter(|o| o.strong()).count(), 1);
    }

    #[test]
    fn of_strikes_alike_the_first_is_taken() {
        for rate in RATES {
            for apart in [0.03, 0.06, 0.15] {
                for second_db in [-3.0, 0.0, 3.0, 6.0] {
                    let s = strikes::two_strikes(apart, second_db, rate, 3);
                    sure_at("two strikes", &s, s.at[0], rate);
                }
            }
            for s in [strikes::ratchet(rate, 1), strikes::switch(rate, 1)] {
                sure_at("the first", &s, s.at[0], rate);
            }
        }
    }

    #[test]
    fn a_first_strike_far_quieter_is_passed_over() {
        let s = strikes::two_strikes(0.15, 20.0, 48_000, 3);
        sure_at("two strikes", &s, s.at[1], 48_000);
    }

    #[test]
    fn a_tear_has_no_clear_start_and_it_says_so() {
        for rate in RATES {
            for seed in 0..4 {
                let s = strikes::tear(rate, seed);
                let b = beat(&sound(&s), rate);
                assert_eq!(b.doubt, Some(Doubt::Swells));
                // Somewhere in its swell, for want of better.
                assert!((0.1..0.7).contains(&(b.at as f64 / rate as f64)), "{}", b.at);
            }
        }
    }

    #[test]
    fn a_sound_already_going_at_its_first_frame_starts_there() {
        let x: Vec<f32> =
            analyze_testkit::signal::sine(440.0, 0.5, 48_000, 48_000).iter().map(|v| *v as f32).collect();
        let b = beat(&[x], 48_000);
        assert!(b.doubt.is_none() && near(b.at, 0, 48_000), "{b:?}");
    }

    #[test]
    fn the_level_doesnt_matter_nor_which_side_its_on() {
        let s = strikes::coin(48_000, 1);
        let want = beat(&sound(&s), 48_000);
        let quiet: Vec<f32> = s.sound.iter().map(|v| (*v * 1e-3) as f32).collect();
        let silence = vec![0.0; quiet.len()];
        assert_eq!(beat(&[silence, quiet], 48_000).at, want.at);
    }

    #[test]
    fn nothing_is_nothing() {
        assert_eq!(beat(&[vec![0.0; 1000]], 48_000), Beat { at: 0, doubt: Some(Doubt::Silent) });
        assert_eq!(beat(&[], 48_000).doubt, Some(Doubt::Silent));
        assert_eq!(beat(&[vec![]], 48_000).doubt, Some(Doubt::Silent));
        assert!(onsets(&[vec![0.0; 1000]], 48_000).is_empty());
    }
}
