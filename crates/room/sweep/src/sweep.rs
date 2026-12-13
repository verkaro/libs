//! The sweep: exponential (Farina's), from 20 Hz, worked out as a function of time, so an IR can
//! be made from a sweep at the rate the recorder actually ran at, nothing resampled. [`Sweep`] is
//! the one sweep, at a peak of 1. [`Plan`] is the file that's played in a room: a tone to set the
//! recorder's gain by, then the sweep `count` times with a `gap` after each for the room to ring
//! out. A plan's samples are what dexter-place's were, so a file it wrote is still known.
//!
//! The arithmetic is `libm`'s, so a sweep's samples are the same on every machine.

use std::f64::consts::PI;

/// The sweep's ends, Hz.
pub const F1: f64 = 20.0;
pub const F2: f64 = 20000.0;
/// Its peak, and the tone's: −3 dBFS.
pub const PEAK: f64 = 0.707_945_784_384_137_9;
/// Silence first, seconds; then the tone, Hz and seconds; then silence before the sweeps.
pub const LEAD: f64 = 0.5;
pub const TONE_HZ: f64 = 1000.0;
pub const TONE: f64 = 5.0;
pub const AFTER_TONE: f64 = 3.0;
/// The sweep fades in over its first 0.1 s (20 to 21.4 Hz, for 10 s), out over its last 5 ms.
pub const FADE_IN: f64 = 0.1;
const FADE_OUT: f64 = 0.005;
/// The tone's fades.
const TONE_FADE: f64 = 0.01;

/// A sweep file's layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    /// Each sweep's length, seconds.
    pub secs: f64,
    pub count: u32,
    /// Silence after each sweep, seconds.
    pub gap: f64,
    /// The file's rate, Hz.
    pub rate: u32,
}

/// A raised cosine from 0 to 1 as `t` goes from 0 to `len`.
pub(crate) fn rise(t: f64, len: f64) -> f64 {
    if t >= len {
        1.0
    } else if t <= 0.0 {
        0.0
    } else {
        0.5 - 0.5 * libm::cos(PI * t / len)
    }
}

/// An exponential sweep from [`F1`] to `top` Hz over `secs`, faded in over its first 0.1 s and
/// out over its last 5 ms.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sweep {
    pub secs: f64,
    pub top: f64,
}

impl Sweep {
    /// The top a sweep can reach at `rate`: 20 kHz, or 0.45 of the rate.
    pub fn top_for(rate: f64) -> f64 {
        F2.min(0.45 * rate)
    }

    /// Its `L`: its length over the log of its span, seconds. Harmonic `n` of the distortion
    /// comes out of the deconvolution `L·ln n` early.
    pub fn l(&self) -> f64 {
        self.secs / libm::log(self.top / F1)
    }

    /// The sweep `t` seconds after it starts, peaking at 1; 0 outside it.
    pub fn at(&self, t: f64) -> f64 {
        if !(0.0..=self.secs).contains(&t) {
            return 0.0;
        }
        let l = self.l();
        let phase = 2.0 * PI * F1 * l * (libm::exp(t / l) - 1.0);
        libm::sin(phase) * rise(t, FADE_IN) * rise(self.secs - t, FADE_OUT)
    }

    /// Its samples at `rate`.
    pub fn samples(&self, rate: u32) -> Vec<f64> {
        let n = (self.secs * rate as f64) as usize;
        (0..n).map(|k| self.at(k as f64 / rate as f64)).collect()
    }
}

impl Plan {
    pub const SECS: f64 = 10.0;
    pub const COUNT: u32 = 4;
    pub const GAP: f64 = 8.0;
    /// When the first sweep starts, seconds.
    pub const FIRST: f64 = LEAD + TONE + AFTER_TONE;

    /// Refused, saying why: a sweep from 1 to 60 s, 1 to 16 of them, a gap of 1 to 60 s, both
    /// in tenths of a second, at 44.1 to 192 kHz.
    pub fn new(secs: f64, count: u32, gap: f64, rate: u32) -> Result<Plan, String> {
        let tenths = |v: f64| ((v * 10.0).round() - v * 10.0).abs() < 1e-6;
        if !tenths(secs) || !tenths(gap) {
            return Err(format!("{secs} s and {gap} s: in tenths of a second"));
        }
        if !(1.0..=60.0).contains(&secs) {
            return Err(format!("a sweep of {secs} s: 1 to 60"));
        }
        if !(1..=16).contains(&count) {
            return Err(format!("{count} sweeps: 1 to 16"));
        }
        if !(1.0..=60.0).contains(&gap) {
            return Err(format!("a gap of {gap} s: 1 to 60"));
        }
        if !(44100..=192_000).contains(&rate) {
            return Err(format!("{rate} Hz: 44100 to 192000"));
        }
        Ok(Plan { secs, count, gap, rate })
    }

    /// The plan's sweep `t` seconds after it starts, at its peak; 0 outside it. It goes to
    /// 20 kHz at every rate a plan allows.
    pub fn sweep(&self, t: f64) -> f64 {
        PEAK * Sweep { secs: self.secs, top: F2 }.at(t)
    }

    /// When sweep `k` (from 0) starts, seconds into the file.
    pub fn start(&self, k: u32) -> f64 {
        Plan::FIRST + k as f64 * self.period()
    }

    /// From one sweep's start to the next's, seconds.
    pub fn period(&self) -> f64 {
        self.secs + self.gap
    }

    /// The whole file's length, seconds.
    pub fn length(&self) -> f64 {
        self.start(self.count)
    }

    /// The file's samples: the tone, then the sweeps.
    pub fn samples(&self) -> Vec<f32> {
        let fs = self.rate as f64;
        let n = (self.length() * fs).round() as usize;
        let starts: Vec<f64> = (0..self.count).map(|k| self.start(k)).collect();
        (0..n)
            .map(|i| {
                let t = i as f64 / fs;
                let tone = t - LEAD;
                let v = if (0.0..TONE).contains(&tone) {
                    PEAK * libm::sin(2.0 * PI * TONE_HZ * tone)
                        * rise(tone, TONE_FADE)
                        * rise(TONE - tone, TONE_FADE)
                } else {
                    starts.iter().map(|s| self.sweep(t - s)).sum()
                };
                v as f32
            })
            .collect()
    }

    /// Its file's name: `sweep-10s-4x-8s-48k.flac`.
    pub fn name(&self) -> String {
        let n = |v: f64| if v.fract() == 0.0 { format!("{v:.0}") } else { format!("{v}") };
        let k = self.rate as f64 / 1000.0;
        format!("sweep-{}s-{}x-{}s-{}k.flac", n(self.secs), self.count, n(self.gap), n(k))
    }

    /// The plan a sweep file was made from, read from its samples (so a renamed file is still
    /// known): the sweeps' length from the first one's, to a tenth of a second; their count;
    /// the gap from the file's length; and every sample checked against the sweep made again.
    pub fn of(samples: &[f32], rate: u32) -> Option<Plan> {
        let fs = rate as f64;
        // What sounds, in runs split by a quarter second of silence.
        let quiet = (0.25 * fs) as usize;
        let mut runs: Vec<(usize, usize)> = vec![];
        for (i, v) in samples.iter().enumerate() {
            if v.abs() > 1e-6 {
                match runs.last_mut() {
                    Some(r) if i - r.1 < quiet => r.1 = i + 1,
                    _ => runs.push((i, i + 1)),
                }
            }
        }
        let count = runs.len().checked_sub(1)? as u32;
        let tenths = |v: f64| (v * 10.0).round() / 10.0;
        let secs = tenths((runs.get(1)?.1 - runs[1].0) as f64 / fs);
        let gap = tenths((samples.len() as f64 / fs - Plan::FIRST) / count as f64 - secs);
        let plan = Plan::new(secs, count, gap, rate).ok()?;
        let made = plan.samples();
        let same = made.len() == samples.len() && made.iter().zip(samples).all(|(a, b)| (a - b).abs() < 1e-6);
        same.then_some(plan)
    }
}
