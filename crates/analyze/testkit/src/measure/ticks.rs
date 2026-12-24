//! Ticks: faults shorter than about 3 ms in a sound that moves, a sample out of place or the wave
//! stepping. `analyze-defects` looks for them in recordings, and under a loud note finds none.
//!
//! The sound is high-passed at 14 kHz, where a synth has little and a tick has plenty. A tick is a
//! millisecond that's 6 dB louder there than any within 50 ms, and over −80 dBFS. **One other loud
//! spot in those 50 ms is passed over,** or the two edges of a dropout would each hide the other.
//!
//! What a start does on purpose looks the same, so [`Ticks::by_start`] is told where the starts are.
//! And where a sound is bright a tick can't be seen, so [`Ticks::hidden`] says how loud one would have
//! to be: no ticks found means none louder than that, and no more.
//!
//! The figures are starting figures, from lunchbox's five sketches at 48 kHz
//! (`../dexter-family/BRIEF-assay-prints.md`, section 5). **Not found:** three clicks or more of about
//! one level within 50 ms of each other, which are as good as a tone; [`Ticks::hidden`] is high there.

use std::ops::Range;

use dsp_biquad::Biquad;

use super::{not_a_number, peak};

/// Where a tick is looked for, Hz and up: four Butterworth two-poles in a row.
const OVER_HZ: f64 = 14_000.0;
/// How much louder than what's round it a tick is, dB.
const OUT_DB: f64 = 6.0;
/// The least a tick is, by the high-pass, dBFS.
pub const TICK_FLOOR_DB: f64 = -80.0;
/// How far either side it's held against, ms, and how much next to it is left out: its own ringing.
const ROUND: usize = 50;
const BESIDE: usize = 2;
/// Ticks this near each other are one, ms.
const ONE: usize = 5;
/// What's at a start: from this long before it to this long after, seconds.
pub const START_SECS: (f64, f64) = (0.002, 0.015);

/// Something that stands out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tick {
    /// The sample it's loudest at by the high-pass: a few after the fault itself.
    pub at: usize,
    /// How loud it is there, by the high-pass, as a level. The fault in the wave is bigger: at 48 kHz a
    /// sample out of place by 10 dB, a step by 15.
    pub level: f64,
}

/// What [`ticks`] found, and what it couldn't have.
#[derive(Clone, Debug, PartialEq)]
pub struct Ticks {
    pub rate: u32,
    /// In the order they come.
    pub found: Vec<Tick>,
    /// For each millisecond of the sound, the size of the smallest step in the wave, as a level, that's
    /// sure to be found there. A sample out of place by as much is easier to see.
    pub hidden: Vec<f64>,
}

/// The ticks in one channel. Refused under 44.1 kHz, which has too little above 14 kHz, and where a
/// sample isn't a number.
pub fn ticks(x: &[f64], rate: u32) -> Result<Ticks, String> {
    if rate < 44_100 {
        return Err(format!("ticks are looked for above 14 kHz, and {rate} Hz has too little there"));
    }
    if let Some(k) = not_a_number(x) {
        return Err(format!("sample {k} isn't a number"));
    }
    let y = high(x, rate);
    let tops: Vec<Tick> = (0..(x.len() * 1000).div_ceil(rate as usize))
        .map(|ms| {
            let mine = millisecond(ms, rate, y.len());
            let (at, level) =
                mine.map(|k| (k, y[k].abs())).fold((0, -1.0), |a, b| if b.1 > a.1 { b } else { a });
            Tick { at, level }
        })
        .collect();

    let (out, floor) = (crate::level(OUT_DB), crate::level(TICK_FLOOR_DB));
    let step = step(rate);
    let (mut found, mut hidden): (Vec<(usize, Tick)>, _) = (vec![], vec![]);
    for (ms, top) in tops.iter().enumerate() {
        let least = (out * round(&tops, ms)).max(floor);
        // At the worst it's against what's there, and has to make up for it first.
        hidden.push((least + top.level) / step);
        if top.level > least {
            match found.last_mut() {
                Some(last) if ms - last.0 <= ONE => {
                    if top.level > last.1.level {
                        *last = (ms, *top);
                    }
                }
                _ => found.push((ms, *top)),
            }
        }
    }
    Ok(Ticks { rate, found: found.into_iter().map(|f| f.1).collect(), hidden })
}

impl Ticks {
    /// Those that aren't at a start, and those that are: [`START_SECS`] round one of `starts`, samples.
    pub fn by_start(&self, starts: &[usize]) -> (Vec<Tick>, Vec<Tick>) {
        let [before, after] = [START_SECS.0, START_SECS.1].map(|s| (s * self.rate as f64).round() as usize);
        let at_one = |t: &Tick| starts.iter().any(|&s| t.at + before >= s && t.at <= s + after);
        self.found.iter().partition(|t| !at_one(t))
    }

    /// The share of the sound, 0 to 1, where a step of `level` might not be found.
    pub fn hides(&self, level: f64) -> f64 {
        let over = self.hidden.iter().filter(|h| **h > level).count();
        over as f64 / self.hidden.len().max(1) as f64
    }

    /// The least level a step could have and still not be found in more than `share` of the sound: what
    /// [`Ticks::hides`] would let by. 0 for no sound.
    pub fn clear_to(&self, share: f64) -> f64 {
        let mut all = self.hidden.clone();
        all.sort_by(|a, b| b.total_cmp(a));
        all.get((share * all.len() as f64) as usize).copied().unwrap_or(0.0)
    }

    /// What a step of `size` reads by the high-pass: [`Ticks::hidden`] in the terms of [`Tick::level`].
    pub fn by_high(&self, size: f64) -> f64 {
        size * step(self.rate)
    }
}

/// The samples of a millisecond, whole ones at any rate.
fn millisecond(ms: usize, rate: u32, len: usize) -> Range<usize> {
    let from = |ms: usize| (ms * rate as usize).div_ceil(1000).min(len);
    from(ms)..from(ms + 1)
}

/// The loudest millisecond round this one, but for one loud spot: another tick, if it's that.
fn round(tops: &[Tick], ms: usize) -> f64 {
    let near = ms.saturating_sub(ROUND)..(ms + ROUND + 1).min(tops.len());
    let loudest = |but: Option<usize>| {
        near.clone()
            .filter(|j| j.abs_diff(ms) > BESIDE && but.is_none_or(|b| j.abs_diff(b) > BESIDE))
            .max_by(|a, b| tops[*a].level.total_cmp(&tops[*b].level))
    };
    loudest(None).and_then(|first| loudest(Some(first))).map_or(0.0, |j| tops[j].level)
}

/// Above 14 kHz.
fn high(x: &[f64], rate: u32) -> Vec<f64> {
    let f = Biquad::highpass(OVER_HZ, std::f64::consts::FRAC_1_SQRT_2, rate as f64);
    let mut y = x.to_vec();
    (0..4).for_each(|_| f.run(&mut y));
    y
}

/// What a step of 1 reads by the high-pass.
fn step(rate: u32) -> f64 {
    peak(&high(&vec![1.0; rate as usize / 100], rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::level;
    use crate::signal::{noise, sine};

    const RATES: [u32; 4] = [44_100, 48_000, 96_000, 192_000];

    /// Half a second of a chord, its top tone where the high-pass can hear it a little.
    fn chord(rate: u32) -> Vec<f64> {
        let mut x = vec![0.0; rate as usize / 2];
        for (hz, amp) in [(110.0, 0.4), (554.4, 0.2), (3000.0, 0.05), (12_000.0, 0.01)] {
            x.iter_mut().zip(sine(hz, amp, rate as usize / 2, rate)).for_each(|(x, v)| *x += v);
        }
        x
    }

    fn near(t: &Ticks, at: usize) -> bool {
        t.found.iter().any(|f| f.at >= at && f.at - at <= t.rate as usize / 1000)
    }

    #[test]
    fn a_step_just_over_the_hidden_level_is_found_wherever_it_is() {
        for rate in RATES {
            let x = crate::signal::faded(chord(rate), rate as usize / 50);
            let clean = ticks(&x, rate).unwrap();
            assert_eq!(clean.found, [], "{rate}");
            for k in 1..40 {
                let at = k * x.len() / 40 + 7 * k;
                // The most in the milliseconds it can be heard in.
                let ms = at * 1000 / rate as usize;
                let by = 1.001 * clean.hidden[ms].max(clean.hidden[ms + 1]);
                for by in [by, -by] {
                    let mut stepped = x.clone();
                    let back = rate as usize / 50;
                    let after = stepped[at..].iter_mut().take(back).enumerate();
                    after.for_each(|(k, v)| *v += by * (1.0 - k as f64 / back as f64));
                    assert!(near(&ticks(&stepped, rate).unwrap(), at), "{rate}: a step of {by} at {at}");
                    let mut moved = x.clone();
                    moved[at] += by;
                    assert!(near(&ticks(&moved, rate).unwrap(), at), "{rate}: a sample by {by} at {at}");
                }
            }
        }
    }

    #[test]
    fn both_edges_of_a_dropout_are_found() {
        for rate in RATES {
            let x = crate::signal::faded(chord(rate), rate as usize / 50);
            for ms in [8, 20, 45] {
                let (at, len) = (rate as usize / 5, ms * rate as usize / 1000);
                let mut cut = x.clone();
                cut[at..at + len].iter_mut().for_each(|v| *v += 0.01);
                let t = ticks(&cut, rate).unwrap();
                assert!(
                    t.found.len() == 2 && near(&t, at) && near(&t, at + len),
                    "{rate}, {ms}: {:?}",
                    t.found
                );
            }
        }
    }

    #[test]
    fn a_train_of_clicks_is_hidden_and_says_so() {
        let mut x = vec![0.0; 48_000];
        x.iter_mut().step_by(960).for_each(|v| *v = 0.01);
        let t = ticks(&x, 48_000).unwrap();
        // Those at the ends have fewer round them.
        assert!(t.found.len() <= 4, "{:?}", t.found);
        assert!(t.hides(0.01) > 0.9, "{}", t.hides(0.01));
    }

    #[test]
    fn in_silence_only_the_floor_hides_one() {
        let t = ticks(&vec![0.0; 48_000], 48_000).unwrap();
        assert_eq!((t.found.len(), t.hidden.len()), (0, 1000));
        let hidden = crate::db(t.hidden[500]);
        assert!((hidden - (TICK_FLOOR_DB - crate::db(step(48_000)))).abs() < 1e-9, "{hidden}");
        assert_eq!((t.hides(level(hidden + 0.1)), t.hides(level(hidden - 0.1))), (0.0, 1.0));
        assert!((crate::db(t.by_high(t.hidden[500])) - TICK_FLOOR_DB).abs() < 1e-9);
        assert_eq!(ticks(&[], 48_000).unwrap().hides(0.0), 0.0);
        assert_eq!(ticks(&[], 48_000).unwrap().clear_to(0.01), 0.0);
    }

    #[test]
    fn a_bright_half_hides_what_the_dark_one_doesnt() {
        let mut x = noise(48_000, 0.1, 4);
        x[24_000..].fill(0.0);
        let share = ticks(&x, 48_000).unwrap().hides(level(-30.0));
        // The 50 ms either side of it are held against it too.
        assert!((0.5..0.56).contains(&share), "{share}");
        // Clear down to a level is just that: at it no more than the share is hidden, and under it more.
        let t = ticks(&x, 48_000).unwrap();
        for share in [0.01, 0.3, 0.7] {
            let clear = t.clear_to(share);
            assert!(t.hides(clear) <= share && t.hides(clear * 0.999_999) > share, "{share}: {clear}");
        }
    }

    #[test]
    fn at_a_start_or_not() {
        let mut x = vec![0.0; 48_000];
        for at in [4_800, 20_000, 30_000] {
            x[at] = 0.1;
        }
        let t = ticks(&x, 48_000).unwrap();
        // One right on it, one 14 ms after it, and one 3 ms before.
        let (apart, at_one) = t.by_start(&[4_800, 20_000 - 672, 30_000 + 144]);
        assert_eq!((apart.len(), at_one.len()), (1, 2), "{t:?}");
        assert!(apart[0].at.abs_diff(30_000) < 24);
    }

    #[test]
    fn near_ones_are_one_and_the_loudest_stands_for_them() {
        let mut x = vec![0.0; 48_000];
        (x[10_000], x[10_150]) = (0.05, 0.1);
        let t = ticks(&x, 48_000).unwrap();
        assert!(t.found.len() == 1 && t.found[0].at.abs_diff(10_150) < 24, "{:?}", t.found);
    }

    #[test]
    fn what_it_cant_look_at_is_refused() {
        assert!(ticks(&[0.0; 100], 32_000).unwrap_err().contains("32000 Hz"));
        assert_eq!(ticks(&[0.0, f64::NAN], 48_000).unwrap_err(), "sample 1 isn't a number");
    }
}
