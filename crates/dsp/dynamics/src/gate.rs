//! A gate for a sound that's a file: the quiet round a strike taken down, with a look ahead so the
//! strike's first edge is never softened. For loot's noise floors (Warren, 2026-12-16), and any
//! tool that tidies a one-shot. Written here, not moved. It isn't one of the shaping units: it has
//! no state to carry from block to block, and runs over the whole sound once.
//!
//! The way it goes, which is the same on every machine:
//!
//! 1. **Open** where the peak of any channel, held a few ms so a zero crossing doesn't close it,
//!    is over the threshold. Both channels follow one gain, so a stereo image doesn't lean.
//! 2. **Held** open for `hold` after the last of that, so a cluck's tail doesn't chatter.
//! 3. **Looked ahead**: wanted open `attack` before it's heard to be, so the gain is all the way
//!    up by the first frame of the strike.
//! 4. **Slewed**: the gain climbs to 1 in `attack` and falls to the floor, `depth` dB down, in
//!    `release`. Never to nothing unless `depth` says.
//!
//! The sound is not changed in length, so what's counted in its frames is still where it was.

/// Ranges, as each is checked: threshold and depth in dB, the times in ms.
pub const THRESHOLD: (f64, f64) = (-90.0, 0.0);
pub const ATTACK: (f64, f64) = (0.0, 500.0);
pub const HOLD: (f64, f64) = (0.0, 2000.0);
pub const RELEASE: (f64, f64) = (1.0, 5000.0);
pub const DEPTH: (f64, f64) = (-90.0, 0.0);

/// How long the detector holds a peak, in seconds.
const DETECT_S: f64 = 0.005;

/// A gate's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Open at a peak above this, in dB.
    pub threshold: f64,
    /// How long the gain takes to come up, in ms; and how far before a strike it starts.
    pub attack: f64,
    /// How long it stays open after the sound drops under the threshold, in ms.
    pub hold: f64,
    /// How long it takes to go down, in ms.
    pub release: f64,
    /// How far it goes down, in dB under 0: -18 leaves a floor of what's there less 18 dB.
    pub depth: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { threshold: -50.0, attack: 1.0, hold: 30.0, release: 80.0, depth: -18.0 }
    }
}

impl Settings {
    /// Whether each is in its range, or why not.
    pub fn check(&self) -> Result<(), String> {
        for (name, v, (lo, hi), unit) in [
            ("threshold", self.threshold, THRESHOLD, "dB"),
            ("attack", self.attack, ATTACK, "ms"),
            ("hold", self.hold, HOLD, "ms"),
            ("release", self.release, RELEASE, "ms"),
            ("depth", self.depth, DEPTH, "dB"),
        ] {
            if !(lo..=hi).contains(&v) {
                return Err(format!("a gate's {name} of {v} isn't from {lo} to {hi} {unit}"));
            }
        }
        Ok(())
    }
}

fn frames(ms: f64, rate: u32) -> usize {
    (ms / 1000.0 * f64::from(rate)).round() as usize
}

/// `channels` gated, in place. They're one length. A depth of 0 leaves them as they are.
pub fn apply(channels: &mut [Vec<f32>], rate: u32, s: &Settings) {
    let n = channels.first().map_or(0, Vec::len);
    if n == 0 || s.depth >= 0.0 {
        return;
    }
    let floor = libm::pow(10.0, s.depth / 20.0);
    let want = wanted(channels, rate, s, n);
    let (attack, release) = (frames(s.attack, rate).max(1), frames(s.release, rate).max(1));
    let (up, down) = ((1.0 - floor) / attack as f64, (1.0 - floor) / release as f64);
    let mut g = if want[0] { 1.0 } else { floor };
    for (k, &open) in want.iter().enumerate() {
        g = if open { (g + up).min(1.0) } else { (g - down).max(floor) };
        for c in channels.iter_mut() {
            c[k] = (f64::from(c[k]) * g) as f32;
        }
    }
}

/// Each frame, whether the gate is to be going up or open there.
fn wanted(channels: &[Vec<f32>], rate: u32, s: &Settings, n: usize) -> Vec<bool> {
    let threshold = libm::pow(10.0, s.threshold / 20.0);
    let decay = libm::exp(-1.0 / (DETECT_S * f64::from(rate)));
    let hold = frames(s.hold, rate);
    let mut want = vec![false; n];
    let (mut peak, mut left) = (0.0f64, 0usize);
    for (k, w) in want.iter_mut().enumerate() {
        let now = channels.iter().map(|c| f64::from(c[k]).abs()).fold(0.0, f64::max);
        peak = now.max(peak * decay);
        if peak >= threshold {
            left = hold + 1;
        }
        if left > 0 {
            *w = true;
            left -= 1;
        }
    }
    // Open before it's heard to be, so the gain is up by the time it is.
    let mut ahead = 0usize;
    for w in want.iter_mut().rev() {
        if *w {
            ahead = frames(s.attack, rate);
        } else if ahead > 0 {
            *w = true;
            ahead -= 1;
        }
    }
    want
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A hiss of -60 dB peak, the same every time, with a 440 Hz strike of 0.5 in the middle.
    fn cluck() -> (Vec<f32>, std::ops::Range<usize>) {
        let mut x = 0x2545_F491_u32;
        let mut v: Vec<f32> = (0..RATE as usize)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                (f64::from(x) / f64::from(u32::MAX) * 2.0 - 1.0) as f32 * 0.001
            })
            .collect();
        let strike = 20_000..28_000;
        for k in strike.clone() {
            let t = (k - strike.start) as f64 / f64::from(RATE);
            v[k] += (0.5 * libm::sin(2.0 * std::f64::consts::PI * 440.0 * t)) as f32;
        }
        (v, strike)
    }

    fn peak(x: &[f32]) -> f64 {
        x.iter().fold(0.0, |m, v| m.max(f64::from(*v).abs()))
    }

    #[test]
    fn the_floor_goes_down_by_its_depth_and_the_strike_is_left_alone() {
        let (was, strike) = cluck();
        let mut is = vec![was.clone()];
        let s = Settings { threshold: -40.0, depth: -20.0, ..Settings::default() };
        apply(&mut is, RATE, &s);
        // Well before the strike, and well after its release, the hiss is a tenth.
        let (before, after) = (2_000..10_000, 40_000..46_000);
        for r in [before, after] {
            let ratio = peak(&is[0][r.clone()]) / peak(&was[r]);
            assert!((ratio - 0.1).abs() < 1e-6, "{ratio}");
        }
        // The strike comes through whole, its first frame too.
        assert_eq!(is[0][strike.clone()], was[strike.clone()]);
    }

    #[test]
    fn it_looks_ahead_so_the_first_edge_is_not_softened() {
        let (was, strike) = cluck();
        // With none, the strike is whole from its second frame, where it's first heard.
        let mut quick = vec![was.clone()];
        apply(&mut quick, RATE, &Settings { threshold: -40.0, attack: 0.0, ..Settings::default() });
        assert_eq!(quick[0][strike.start + 1..strike.end], was[strike.start + 1..strike.end]);
        // With a long one, the gain is up before it, and the strike is whole from its first.
        let mut slow = vec![was.clone()];
        apply(&mut slow, RATE, &Settings { threshold: -40.0, attack: 20.0, ..Settings::default() });
        assert_eq!(slow[0][strike.clone()], was[strike]);
    }

    #[test]
    fn the_gain_never_moves_faster_than_its_times() {
        // A hiss under the threshold, and a steady 1 where it opens: out over in is the gain.
        let mut x = vec![vec![0.001f32; RATE as usize]];
        x[0][20_000..28_000].fill(1.0);
        let s =
            Settings { threshold: -40.0, attack: 5.0, release: 50.0, depth: -30.0, ..Settings::default() };
        let floor = libm::pow(10.0, -30.0 / 20.0);
        let mut is = x.clone();
        apply(&mut is, RATE, &s);
        let gain: Vec<f64> = is[0].iter().zip(&x[0]).map(|(a, b)| f64::from(*a) / f64::from(*b)).collect();
        let (up, down) = ((1.0 - floor) / 240.0, (1.0 - floor) / 2400.0);
        assert!((gain[0] - floor).abs() < 1e-6 && (gain[24_000] - 1.0).abs() < 1e-6);
        assert!((gain[RATE as usize - 1] - floor).abs() < 1e-6);
        for pair in gain.windows(2) {
            let d = pair[1] - pair[0];
            assert!(d <= up + 1e-6 && -d <= down + 1e-6, "{d}");
        }
    }

    #[test]
    fn two_channels_have_one_gain_and_nothing_is_added_or_lost() {
        let (was, _) = cluck();
        let mut two = vec![was.clone(), was.iter().map(|v| v * -0.5).collect()];
        apply(&mut two, RATE, &Settings { threshold: -40.0, ..Settings::default() });
        assert_eq!(two[0].len(), was.len());
        for (a, b) in two[0].iter().zip(&two[1]) {
            assert!((f64::from(*a) * -0.5 - f64::from(*b)).abs() < 1e-7);
        }
        // Run again, the same bits.
        let mut again = vec![was.clone(), was.iter().map(|v| v * -0.5).collect()];
        apply(&mut again, RATE, &Settings { threshold: -40.0, ..Settings::default() });
        assert_eq!(two, again);
    }

    #[test]
    fn no_depth_leaves_it_as_it_was_and_the_settings_are_checked() {
        let (was, _) = cluck();
        let mut is = vec![was.clone()];
        apply(&mut is, RATE, &Settings { depth: 0.0, ..Settings::default() });
        assert_eq!(is[0], was);
        assert!(Settings::default().check().is_ok());
        assert!(Settings { release: 0.0, ..Settings::default() }.check().unwrap_err().contains("release"));
        assert!(Settings { threshold: 3.0, ..Settings::default() }.check().is_err());
        assert!(Settings { depth: f64::NAN, ..Settings::default() }.check().is_err());
    }
}
