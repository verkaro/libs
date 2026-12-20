//! What really came off, where the filter never learned: the take's own pauses. And from that, whether
//! the noise is still what the room tone said it was.
//!
//! **Only quiet frames count.** A pause may have a breath in it, or a page turned. So a frame is judged by
//! how loud the anchor is in [`HEARD`], and the filter works under that: what picks the frames isn't what's
//! measured in them. Quiet is as loud as the room tone was. If the pauses aren't, but keep to one level
//! between them, it's the noise that has changed, and they're measured as they are.
//!
//! **A cut is the middle frame's,** before and after, not all of them added up: in the bass so little is
//! left of the noise that the end of one breath would outweigh it.

use crate::{Complex, db};
use dsp_stft::Stft;
use std::ops::Range;

/// Where a frame's listened to for whether it's quiet, Hz.
pub const HEARD: (f64, f64) = (500.0, 4000.0);

/// How close to the room tone a quiet frame is, dB, either way; and how much louder the noise can be
/// before it's said to have changed.
pub const WITHIN: f64 = 3.0;

/// How far the cut can fall short of the room tone's before the noise is said to have changed, dB.
pub const SHORT: f64 = 3.0;

/// The least of quiet frames to go by, s.
pub const ENOUGH: f64 = 5.0;

/// What came off in a band, dB.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    /// Hz.
    pub band: (f64, f64),
    /// In the room tone the filter learned from.
    pub tone: f64,
    /// In what it never saw.
    pub seen: f64,
    /// How much louder the noise was there, at the anchor, than in the room tone.
    pub louder: f64,
}

impl Cut {
    /// Whether the noise isn't what it was: louder, or less of it coming off.
    pub fn changed(&self) -> bool {
        self.louder > WITHIN || self.seen < self.tone - SHORT
    }
}

/// What the pauses say.
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    /// How long the frames it goes by are, s. Under [`ENOUGH`], go by something else.
    pub seconds: f64,
    /// How much louder they are than the room tone in [`HEARD`], dB. Within [`WITHIN`] either way, unless
    /// the noise has changed there.
    pub heard: f64,
    /// The bands asked for, in order.
    pub cuts: Vec<Cut>,
    /// Which of the pauses' frames it goes by, counted from 0 as they were given. Where it says the noise
    /// has changed, these are what to listen to: a breath in every pause reads as a new noise, and only where
    /// it comes from tells them apart.
    pub frames: Vec<usize>,
}

impl Verdict {
    /// Where the noise has changed, Hz. Empty if it hasn't.
    pub fn changed(&self) -> Vec<(f64, f64)> {
        let mut out: Vec<_> = self.cuts.iter().filter(|c| c.changed()).map(|c| c.band).collect();
        if self.heard.abs() > WITHIN {
            out.push(HEARD);
        }
        out
    }
}

/// A frame's powers: where it's listened to, and in each band before and after.
struct Frame {
    heard: f64,
    bands: Vec<(f64, f64)>,
}

/// Every frame it's given is two spectra in step, the anchor's and the cleaned one's: a
/// [`Listen`](crate::Listen) of two.
pub struct Witness {
    /// From one frame to the next, s.
    hop: f64,
    heard: Range<usize>,
    bands: Vec<((f64, f64), Range<usize>)>,
    tone: Vec<Frame>,
    pauses: Vec<Frame>,
}

/// The middle one. 0 for none.
fn middle(x: impl Iterator<Item = f64>) -> f64 {
    part(x, 0.5)
}

fn part(x: impl Iterator<Item = f64>, part: f64) -> f64 {
    let mut x: Vec<f64> = x.collect();
    x.sort_by(f64::total_cmp);
    x.get((x.len() as f64 * part) as usize).copied().unwrap_or(0.0)
}

impl Witness {
    /// To say what comes off in each of `bands`, Hz.
    pub fn new(stft: &Stft, rate: f64, bands: &[(f64, f64)]) -> Witness {
        let k = |hz: f64| ((hz / stft.hz(1, rate) - 1e-9).ceil() as usize).min(stft.bins());
        let heard = k(HEARD.0)..k(HEARD.1);
        assert!(!heard.is_empty(), "a rate over {} Hz", 2.0 * HEARD.0);
        Witness {
            hop: stft.hop() as f64 / rate,
            heard,
            bands: bands.iter().map(|b| (*b, k(b.0)..k(b.1))).collect(),
            tone: vec![],
            pauses: vec![],
        }
    }

    fn frame(&self, frame: &[Vec<Complex<f64>>]) -> Frame {
        let power = |j: usize, r: &Range<usize>| frame[j][r.clone()].iter().map(|v| v.norm_sqr()).sum();
        Frame {
            heard: power(0, &self.heard),
            bands: self.bands.iter().map(|(_, r)| (power(0, r), power(1, r))).collect(),
        }
    }

    /// A frame of the room tone the filter learned from.
    pub fn tone(&mut self, frame: &[Vec<Complex<f64>>]) {
        self.tone.push(self.frame(frame));
    }

    /// A frame from a pause ([`Phrases::resting`](crate::Phrases::resting)), or of room tone the filter
    /// didn't learn from.
    pub fn pause(&mut self, frame: &[Vec<Complex<f64>>]) {
        self.pauses.push(self.frame(frame));
    }

    /// What they say. None without room tone, or a frame quiet enough to go by.
    pub fn verdict(&self) -> Option<Verdict> {
        let level = middle(self.tone.iter().map(|f| f.heard));
        let near = |level: f64| -> Vec<usize> {
            let heard = |k: &usize| self.pauses[*k].heard;
            (0..self.pauses.len()).filter(|k| db(heard(k) / level).abs() <= WITHIN).collect()
        };
        if level <= 0.0 {
            return None;
        }
        let mut by = near(level);
        // The quietest the pauses get, but for a stray frame or two: if most of the rest is as loud, it's
        // what the noise is now. A breath leaves some frames at the old level, unless it fills every pause.
        let floor = part(self.pauses.iter().map(|f| f.heard), 0.02);
        let steady = near(floor);
        if by.len() as f64 * self.hop < ENOUGH
            && db(middle(steady.iter().map(|k| self.pauses[*k].heard)) / level).abs() > WITHIN
            && 2 * steady.len() > self.pauses.len()
        {
            by = steady;
        }
        if by.is_empty() {
            return None;
        }
        let cuts = self.bands.iter().enumerate().map(|(i, (band, _))| {
            let tone = |f: fn(&(f64, f64)) -> f64| middle(self.tone.iter().map(|t| f(&t.bands[i])));
            let seen = |f: fn(&(f64, f64)) -> f64| middle(by.iter().map(|k| f(&self.pauses[*k].bands[i])));
            let (before, after) = (tone(|b| b.0), tone(|b| b.1));
            let (now, left) = (seen(|b| b.0), seen(|b| b.1));
            Cut { band: *band, tone: db(before / after), seen: db(now / left), louder: db(now / before) }
        });
        Some(Verdict {
            seconds: by.len() as f64 * self.hop,
            heard: db(middle(by.iter().map(|k| self.pauses[*k].heard)) / level),
            cuts: cuts.collect(),
            frames: by,
        })
    }
}
