//! A delay line read between its samples (2026-12-14, for solana, the string ensemble synth,
//! whose three swept lines make its ensemble). Written here, not moved.
//!
//! A [`Delay`] is written a sample at a time and read any time back, a part of a sample and all,
//! through third-order Lagrange interpolation: the four samples round the place, no state. So a
//! read depends only on where it reads, a delay that moves every sample costs no more than one
//! that stands, and the same delays give the same bits at any block size. An allpass
//! interpolator would be flatter, but it keeps a state that a moving delay upsets.
//!
//! **What it costs.** At a whole number of samples a read is the sample, exactly. Half way
//! between two it's a low-pass: 0.5 dB down at a fifth of the sample rate (10 kHz at 48), 3 dB
//! at a third.
//!
//! Plain arithmetic, the same on every machine. Nothing allocates once it's made, so it may run
//! on JACK's thread.

#[cfg(test)]
mod tests;

/// The shortest delay read, samples: the interpolation needs one sample newer than the place.
pub const MIN: f64 = 1.0;

/// A delay line of up to a given length.
#[derive(Clone, Debug)]
pub struct Delay {
    ring: Box<[f64]>,
    /// Where the next sample goes.
    at: usize,
    max: f64,
}

impl Delay {
    /// A line that reads back as far as `max` samples (at least [`MIN`]), silent.
    pub fn new(max: usize) -> Delay {
        let max = max.max(1);
        // The two samples past the longest delay, and the one being written.
        let len = (max + 3).next_power_of_two();
        Delay { ring: vec![0.0; len].into_boxed_slice(), at: 0, max: max as f64 }
    }

    /// The longest delay it reads, samples.
    pub fn max(&self) -> f64 {
        self.max
    }

    /// Silent again.
    pub fn clear(&mut self) {
        self.ring.fill(0.0);
    }

    /// The next sample in.
    #[inline]
    pub fn write(&mut self, x: f64) {
        self.ring[self.at] = x;
        self.at = (self.at + 1) & (self.ring.len() - 1);
    }

    /// The line `delay` samples before the sample last written, held to [`MIN`] to
    /// [`Delay::max`] (not a number reads as [`MIN`]).
    #[inline]
    pub fn read(&self, delay: f64) -> f64 {
        let d = if delay >= MIN { delay.min(self.max) } else { MIN };
        let whole = d as usize;
        let f = d - whole as f64;
        let mask = self.ring.len() - 1;
        // The sample `n` before the last written.
        let back = |n: usize| self.ring[self.at.wrapping_sub(1 + n) & mask];
        // The weights at f for samples at −1, 0, 1 and 2 past the whole delay.
        let (a, b, c) = (f + 1.0, f - 1.0, f - 2.0);
        back(whole - 1) * (-f * b * c / 6.0)
            + back(whole) * (a * b * c / 2.0)
            + back(whole + 1) * (-a * f * c / 2.0)
            + back(whole + 2) * (a * f * b / 6.0)
    }
}
