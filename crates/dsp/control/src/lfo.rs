//! A slow wave that moves something: a delay, a filter's corner, a gain (2026-12-24, for futz's
//! Modulation: `../dexter-family/BRIEF-futz-modulation.md`, step M1). Here beside [`Ramp`] and [`Fade`],
//! so any unit can have one. No audio: a place in a cycle a sample, and the wave there. Written here, not
//! moved, but for [`Counted`], which is solana's.
//!
//! - [`Lfo`] works its place out from the sample's number, `frac(start + n·hz/rate)`, so a part of a file
//!   run alone ([`Lfo::start_at`]) has the whole's to the bit. A new rate glides there.
//! - [`Counted`] adds a step a sample, so it's right only if every sample before was run. For solana's
//!   chorus and ensemble, whose bits it keeps. Nothing new uses it.
//! - [`Shape`] is the wave: a sine, a triangle, or a square with its edges rounded. No saw: on a swept delay
//!   its jump clicks.
//!
//! The two forms part in the last few bits, so a sound made on one is never the other's to the bit.
//!
//! [`Ramp`]: crate::Ramp
//! [`Fade`]: crate::Fade

#[cfg(test)]
mod tests;

use std::f64::consts::{PI, TAU};

use crate::samples;

/// How long a new rate takes to arrive, seconds.
pub const GLIDE_S: f64 = 0.010;
/// How long a square's edge takes, seconds. A starting figure (the brief's choice 9).
pub const EDGE_S: f64 = 0.002;

/// The wave, by its place in its cycle. All three run from −1 to 1, rise through 0 at the cycle's start and
/// fall through it half way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Shape {
    #[default]
    Sine,
    Triangle,
    /// Each edge half a sine, [`EDGE_S`] long, its middle where the sine's zero is. At 250 Hz and over the
    /// edges meet, and it's the sine.
    Square,
}

/// Where a wave is at a sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    /// Its place in its cycle, 0 up to 1.
    pub place: f64,
    /// Its rate there, Hz: a square's edges are a time, so they take more of a faster cycle.
    pub hz: f64,
}

impl At {
    /// The wave here, −1 to 1.
    #[inline]
    pub fn wave(self, shape: Shape) -> f64 {
        let p = self.place;
        match shape {
            Shape::Sine => libm::sin(TAU * p),
            Shape::Triangle if p < 0.25 => 4.0 * p,
            Shape::Triangle if p < 0.75 => 2.0 - 4.0 * p,
            Shape::Triangle => 4.0 * p - 4.0,
            Shape::Square => {
                let edge = (EDGE_S * self.hz).min(0.5);
                // How far past the middle of the nearest edge, and whether that one rises.
                let (past, way) = match p {
                    p if p < 0.25 => (p, 1.0),
                    p if p < 0.75 => (p - 0.5, -1.0),
                    p => (p - 1.0, 1.0),
                };
                if past.abs() < 0.5 * edge {
                    way * libm::sin(PI * past / edge)
                } else if past < 0.0 {
                    -way
                } else {
                    way
                }
            }
        }
    }

    /// The same wave `by` of a cycle further on (or back, below 0): another line's, or the other side's.
    #[inline]
    pub fn ahead(self, by: f64) -> At {
        At { place: frac(self.place + by), hz: self.hz }
    }
}

/// A slow wave's place, worked out from the sample's number.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lfo {
    rate: f64,
    /// The place it's worked out from, and how many samples ago that was.
    anchor: f64,
    n: u64,
    /// The rate at the anchor, and the one it's gliding to over `glide` samples. Settled, they're the same.
    from: f64,
    to: f64,
    glide: u64,
}

impl Lfo {
    /// At `hz`, 0 or more, its first sample `start` of the way through its cycle, at `rate` samples a second.
    pub fn new(hz: f64, start: f64, rate: f64) -> Lfo {
        let glide = samples(GLIDE_S, rate).max(1) as u64;
        Lfo { rate, anchor: frac(start), n: 0, from: hz, to: hz, glide }
    }

    /// Where in its cycle the file's first sample is, in place of what `new` was given. Before anything is run.
    pub fn start(&mut self, start: f64) {
        self.anchor = frac(start);
    }

    /// The next sample is the file's sample `n`, its first being 0. Before anything is run. It's the whole
    /// file's from there to the bit, if the rate was steady before.
    pub fn start_at(&mut self, n: u64) {
        (self.n, self.from) = (n, self.to);
    }

    /// At `hz` at once, as if it had never been at another. Before anything is run: later, the place jumps.
    pub fn jump(&mut self, hz: f64) {
        (self.from, self.to) = (hz, hz);
    }

    /// A new rate from the next sample, reached in a straight line over [`GLIDE_S`] from the rate it's at.
    /// The place never jumps, nor does the rate. The rate it's going to already changes nothing.
    pub fn retarget(&mut self, hz: f64) {
        if hz != self.to {
            let At { place, hz: now } = self.now();
            (self.anchor, self.n, self.from, self.to) = (place, 0, now, hz);
        }
    }

    /// Where the next sample is.
    #[inline]
    pub fn now(&self) -> At {
        let n = self.n as f64;
        if self.from == self.to {
            return At { place: frac(self.anchor + n * self.to / self.rate), hz: self.to };
        }
        // The sum of a rate on a straight line.
        let (more, over) = (self.to - self.from, self.glide as f64);
        At {
            place: frac(self.anchor + n * self.from / self.rate + more * n * n / (2.0 * over * self.rate)),
            hz: self.from + more * (n / over),
        }
    }

    /// Where this sample is; then on to the next.
    #[inline]
    pub fn advance(&mut self) -> At {
        let at = self.now();
        self.n += 1;
        if self.from != self.to && self.n == self.glide {
            // Arrived: worked out from here on.
            (self.anchor, self.n, self.from) = (self.now().place, 0, self.to);
        }
        at
    }

    /// The rate it's at, or going to.
    pub fn target(&self) -> f64 {
        self.to
    }

    /// Whether it has reached its rate.
    pub fn done(&self) -> bool {
        self.from == self.to
    }
}

/// A slow wave's place, counted: a step added a sample, as solana's three sweeps are (its `chorus.rs` and
/// `ensemble.rs`), to the bit. It can't start part way through a file, and its rate never changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Counted {
    place: f64,
    step: f64,
}

impl Counted {
    /// At `hz`, its first sample `start` of the way through its cycle, at `rate` samples a second.
    pub fn new(hz: f64, start: f64, rate: f64) -> Counted {
        Counted { place: start - start.floor(), step: hz / rate }
    }

    /// Where this sample is in its cycle; then on to the next.
    #[inline]
    pub fn advance(&mut self) -> f64 {
        let place = self.place;
        self.place += self.step;
        if self.place >= 1.0 {
            self.place -= 1.0;
        }
        place
    }
}

/// The part of `x` over a whole number, 0 up to 1.
#[inline]
fn frac(x: f64) -> f64 {
    let part = x - libm::floor(x);
    // A hair below a whole number rounds up to 1.
    if part < 1.0 { part } else { 0.0 }
}
