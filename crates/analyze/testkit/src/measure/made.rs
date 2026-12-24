//! What's read off a finished sound, one channel of it: how it begins and ends, when it has fallen
//! away, and the gaps in it.

use super::peak;

/// How much of a sound's end is looked at, seconds.
const EDGE_SECS: f64 = 0.010;

/// The first sample that isn't a number, or is without end.
pub fn not_a_number(x: &[f64]) -> Option<usize> {
    x.iter().position(|v| !v.is_finite())
}

/// The first sample's magnitude: over nothing much, the sound begins with a step up from silence. Only the
/// first, since a note that starts at once is well up by the next few (Warren, 2026-12-23; it was the first
/// 10 ms). A jump after a first sample of nothing is a tick, and [`ticks`](super::ticks) finds it.
pub fn begins(x: &[f64]) -> f64 {
    x.first().map_or(0.0, |v| v.abs())
}

/// The largest magnitude in the last 10 ms: over nothing much, the sound is cut off.
pub fn ends(x: &[f64], rate: u32) -> f64 {
    let edge = (EDGE_SECS * rate as f64).round() as usize;
    peak(&x[x.len().saturating_sub(edge)..])
}

/// The last sample over `db` dB under the loudest: after it the sound has fallen by that much and
/// stays there. `None` for silence.
pub fn falls_by(x: &[f64], db: f64) -> Option<usize> {
    let under = peak(x) * crate::level(-db);
    x.iter().rposition(|v| v.abs() > under)
}

/// A stretch of a sound with nothing in it, in samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    pub at: usize,
    pub len: usize,
}

/// The gaps in a sound: every stretch longer than `secs` with no sample over `under`, a level. The
/// quiet before the sound starts and after it ends isn't a gap.
pub fn silences(x: &[f64], under: f64, secs: f64, rate: u32) -> Vec<Gap> {
    let mut gaps = vec![];
    let mut last = None;
    for (k, _) in x.iter().enumerate().filter(|(_, v)| v.abs() > under) {
        let at = last.map_or(k, |l| l + 1);
        if (k - at) as f64 > secs * rate as f64 {
            gaps.push(Gap { at, len: k - at });
        }
        last = Some(k);
    }
    gaps
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::sine;

    const R: u32 = 48_000;

    #[test]
    fn the_first_sample_and_the_last_ten_ms_and_no_more() {
        let mut x = vec![0.5; 4800];
        x[0] = -0.001;
        x[4320..].fill(-0.002);
        assert_eq!((begins(&x), ends(&x, R)), (0.001, 0.002));
        // Shorter than that, it's all of it; and nothing has no edges.
        assert_eq!((begins(&x[400..500]), ends(&x[400..500], R)), (0.5, 0.5));
        assert_eq!((begins(&[]), ends(&[], R)), (0.0, 0.0));
        // A note from its first moment begins with nothing, however soon it's loud.
        assert_eq!(begins(&sine(1000.0, 1.0, 480, R)), 0.0);
    }

    #[test]
    fn a_sound_has_fallen_when_it_stays_down() {
        // A quiet stretch it comes back from isn't the end of it.
        let mut x = vec![0.0; 1000];
        (x[10], x[20], x[700], x[800]) = (1.0, -0.5, 0.02, 0.009);
        assert_eq!(falls_by(&x, 40.0), Some(700));
        assert_eq!(falls_by(&x, 3.0), Some(10));
        assert_eq!(falls_by(&[0.0; 10], 40.0), None);
    }

    #[test]
    fn gaps_are_between_sounds_and_longer_than_asked() {
        let mut x = vec![1.0; 10_000];
        for (at, len) in [(0, 900), (2000, 480), (4000, 481), (6000, 2000), (9500, 500)] {
            x[at..at + len].fill(0.0009);
        }
        let gaps = silences(&x, 0.001, 0.010, R);
        assert_eq!(gaps, [Gap { at: 4000, len: 481 }, Gap { at: 6000, len: 2000 }]);
        // A wave's own crossings aren't gaps, and silence is no sound to have one in.
        assert_eq!(silences(&sine(50.0, 1.0, 9600, R), 0.001, 0.001, R), []);
        assert_eq!(silences(&[0.0; 9600], 0.001, 0.001, R), []);
    }

    #[test]
    fn what_isnt_a_number_is_found() {
        assert_eq!(not_a_number(&[0.0, 1.0]), None);
        assert_eq!(not_a_number(&[0.0, f64::INFINITY, f64::NAN]), Some(1));
    }
}
