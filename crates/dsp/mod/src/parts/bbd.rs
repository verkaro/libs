//! BBD (solana, 2026-12-14): the ensemble's three lines as bucket brigades, heard in the ensemble's
//! place when it's asked for. The sweeps, their depth and the three places in stereo are the
//! ensemble's own; what differs is the line.
//!
//! A bucket brigade is a chain of charges, each handed on at the tick of a clock. It samples
//! what goes in once a tick, holds what comes out until the next, and delays by the buckets
//! over the clock's rate, so a sweep moves the clock. Here:
//!
//! - three chains of [`BUCKETS`], each on a clock of its own, at 18 to 44 kHz;
//! - each output sample is the average of what the chain held during it;
//! - a soft, lopsided overload on the way in, as a chain's charges have (`dsp-drive`'s `offset_tanh`);
//! - a filter before and one after, both at [`CORNER_HZ`].
//!
//! **Where a clock is hangs on every sample before,** since it has counted a rate that moves: there's no
//! working it out from the sample's number, as there is for the LFOs.
//!
//! Not modelled: clock hiss, and the companding that hides it. The figures are solana's first
//! guess at such a device, not the Solina's circuit (its `docs/decisions.md`).

use std::f64::consts::FRAC_1_SQRT_2;

use dsp_biquad::{Biquad, First};
use dsp_drive::curve::offset_tanh;

use super::ensemble::{LINES, PAN, WET};
use super::flush;

/// Buckets a chain: the clock ticks this many times in a delay's length.
pub const BUCKETS: usize = 256;
/// The filters each side of the chains, Hz, 12 dB an octave each.
pub const CORNER_HZ: f64 = 9_000.0;
/// The overload: how hard it's driven, and how far off the middle.
const DRIVE: f64 = 0.6;
const BIAS: f64 = 0.2;
/// The overload leans, so it leaves a standing level; taken off below this, Hz.
const BLOCK_HZ: f64 = 10.0;

/// One chain and its clock.
pub(super) struct Chain {
    pub buckets: [f64; BUCKETS],
    pub at: usize,
    /// What's on its output until the next tick.
    pub held: f64,
    /// How far the clock is through a tick.
    pub phase: f64,
}

impl Chain {
    /// One output sample, with `ticks` of the clock in it (any number, whole or not), the input
    /// having gone from `was` to `now` across it.
    #[inline]
    pub fn next(&mut self, was: f64, now: f64, ticks: f64) -> f64 {
        let every = 1.0 / ticks;
        let mut due = (1.0 - self.phase) * every;
        let (mut from, mut out) = (0.0, 0.0);
        while due <= 1.0 {
            out += self.held * (due - from);
            // The input as it was at the tick itself, between the two samples.
            self.held = std::mem::replace(&mut self.buckets[self.at], was + (now - was) * due);
            self.at = (self.at + 1) % BUCKETS;
            from = due;
            due += every;
        }
        out += self.held * (1.0 - from);
        self.phase = 1.0 - (due - 1.0) * ticks;
        out
    }
}

/// The three chains.
pub struct Bbd {
    chains: [Chain; LINES],
    block: First,
    block_state: [f64; 2],
    before: Biquad,
    before_state: [f64; 4],
    after: Biquad,
    after_state: [[f64; 4]; 2],
    /// The last sample into the chains.
    was: f64,
}

/// The overload: a slope of 1 about nothing, and nothing in for nothing out, to the bit.
#[inline]
pub(super) fn overload(x: f64) -> f64 {
    offset_tanh(DRIVE, BIAS, x)
}

/// What takes off the overload's standing level.
pub(crate) fn blocker(rate: f64) -> First {
    First::highpass(BLOCK_HZ, rate)
}

/// The filter each side of the chains.
pub(crate) fn corner(rate: f64) -> Biquad {
    Biquad::lowpass(CORNER_HZ, FRAC_1_SQRT_2, rate)
}

impl Bbd {
    /// The chains at `rate` samples a second, their clocks a third of a tick apart.
    pub fn new(rate: f64) -> Bbd {
        Bbd {
            chains: std::array::from_fn(|k| Chain {
                buckets: [0.0; BUCKETS],
                at: 0,
                held: 0.0,
                phase: k as f64 / LINES as f64,
            }),
            block: blocker(rate),
            block_state: [0.0; 2],
            before: corner(rate),
            before_state: [0.0; 4],
            after: corner(rate),
            after_state: [[0.0; 4]; 2],
            was: 0.0,
        }
    }

    /// The next dry sample in, each chain delaying by its own of `delays` (samples), and left
    /// and right out.
    #[inline]
    pub fn next(&mut self, dry: f64, delays: [f64; LINES]) -> (f64, f64) {
        let mut x = [overload(dry)];
        self.block.process(&mut x, &mut self.block_state);
        flush(&mut self.block_state);
        self.before.process(&mut x, &mut self.before_state);
        flush(&mut self.before_state);
        let now = if x[0].abs() < 1e-30 { 0.0 } else { x[0] };
        let was = std::mem::replace(&mut self.was, now);
        let (mut l, mut r) = (0.0, 0.0);
        for ((chain, delay), pan) in self.chains.iter_mut().zip(delays).zip(PAN) {
            let out = chain.next(was, now, BUCKETS as f64 / delay);
            l += pan.0 * out;
            r += pan.1 * out;
        }
        let mut out = [[WET * l], [WET * r]];
        for (x, state) in out.iter_mut().zip(&mut self.after_state) {
            self.after.process(x, state);
            flush(state);
        }
        (out[0][0], out[1][0])
    }
}
