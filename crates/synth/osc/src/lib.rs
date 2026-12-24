//! A synth's sources (2026-12-14, for mogi, a one-voice synth, and the string ensemble engine
//! after it): an oscillator whose shapes are drawn from a phase counter, its jumps rounded by
//! polyBLEP and its corners by polyBLAMP (Välimäki and others' two-sample forms), [`noise`],
//! [`drift`], [`divide`] (an organ's octaves, halved down from one master) and
//! [`fast::exp2`] for a pitch in octaves made a frequency once a sample. A sine, a step that may
//! be negative ([`Osc::next_tz`]), and hard sync ([`sync`]) are for lunchbox (2026-12-22).
//!
//! **What folds back through zero, at twice 48 kHz,** grows with the pitch and how far it's moved. Below
//! 20 kHz, against the wave's own tone, a carrier moved by its own pitch and three times as far as it's
//! high, so it runs backward for much of each cycle (measured 2026-12-22, by what assay's `aliasing`
//! reads):
//!
//! | carrier | sine | triangle | saw | square |
//! |---|---|---|---|---|
//! | 115 Hz | under −200 dB | −110 dB | −75 | −72 |
//! | 445 Hz | under −200 | −85 | −63 | −61 |
//! | 995 Hz | under −200 | −72 | −57 | −60 |
//! | 4195 Hz | under −200 | −49 | −47 | −46 |
//!
//! With nothing corrected the saw at 995 Hz is −32 dB. A sample's correction goes by that sample's step, in
//! `next` as in `next_tz`, so a jump crossed just as the step turns is rounded a little wrong.
//! Remembering the step before, to round it by, was tried and measured no better.
//!
//! Plain arithmetic throughout, so the same settings give the same bits on every machine, at
//! any block size. Nothing here allocates, so it may run on JACK's thread.
//!
//! Written here, not moved.

pub mod divide;
#[cfg(test)]
mod divide_tests;
pub mod drift;
pub mod fast;
pub mod noise;
pub mod sync;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tests;

use std::f64::consts::TAU;

use dsp_control::{Aliasing, Facts};

/// The largest step of phase a sample: past this an oscillator is above half the sample rate,
/// and its corrections would overlap.
pub const MAX_STEP: f64 = 0.45;

/// A wave. Each has no mean, so a change of shape moves no DC: it swings within −1 to 1, but
/// for a pulse narrower or wider than a square, whose mean is taken off, so its short side
/// reaches further (1.7 and −0.3 at 0.15).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Triangle,
    /// Half triangle and half saw, the shark's tooth: up to a half, down to nothing, a drop.
    TriSaw,
    /// Rising, with a drop.
    Saw,
    /// Falling, with a jump up.
    ReverseSaw,
    /// High for this part of its cycle (0 to 1), then low; 0.5 is a square.
    Pulse(f64),
    /// From 0, rising. It has nothing to correct.
    Sine,
}

/// One oscillator: where it is in its cycle, 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Osc {
    phase: f64,
    wrapped: Option<f64>,
}

impl Osc {
    /// What a rack has to know of one playing `shape`. A steady sine makes only itself; the rest fold back
    /// some, by the crate's table.
    pub fn facts(shape: Shape) -> Facts {
        let aliasing = if shape == Shape::Sine { Aliasing::None } else { Aliasing::Fault };
        Facts { aliasing, ..Facts::SOURCE }
    }

    pub fn new(phase: f64) -> Osc {
        let mut o = Osc::default();
        o.set_phase(phase);
        o
    }

    /// To a place in the cycle (only its fraction counts).
    pub fn set_phase(&mut self, phase: f64) {
        let p = phase - phase.floor();
        self.phase = if p < 1.0 { p } else { 0.0 };
        self.wrapped = None;
    }

    pub fn phase(&self) -> f64 {
        self.phase
    }

    /// Whether the last sample's step went over the end of a cycle, either way, and how far through that
    /// step it was, 0 to 1. What resets a [`sync::Synced`].
    #[inline]
    pub fn wrapped(&self) -> Option<f64> {
        self.wrapped
    }

    /// The sample where it is, then on by `step` of a cycle (the frequency over the sample rate,
    /// held to 0 to [`MAX_STEP`]). The step may change every sample, as it does under frequency
    /// modulation.
    #[inline]
    pub fn next(&mut self, shape: Shape, step: f64) -> f64 {
        let dt = step.clamp(0.0, MAX_STEP);
        let p = self.phase;
        let v = shape.at(p, dt);
        self.phase = frac(p + dt);
        self.wrapped = (p + dt >= 1.0).then(|| ((1.0 - p) / dt).min(1.0));
        v
    }

    /// [`Osc::next`] with a step that may be negative, held to ±[`MAX_STEP`]: the cycle runs backward
    /// while it is, as frequency modulation deeper than the pitch wants (through zero). A step that
    /// isn't negative gives `next`'s bits.
    ///
    /// A jump or a corner is corrected by how far it is and how fast the phase moves, and comes out
    /// the same whichever way it's crossed: a saw's drop is, backward, a rise, and what's before it is
    /// what was after.
    #[inline]
    pub fn next_tz(&mut self, shape: Shape, step: f64) -> f64 {
        let step = step.clamp(-MAX_STEP, MAX_STEP);
        if step >= 0.0 {
            return self.next(shape, step);
        }
        let v = shape.at(self.phase, -step);
        // Under 0 by a hair, a cycle on is 1 to the last bit, which is 0: it hasn't left.
        let (from, on) = (self.phase, self.phase + step);
        let p = if on < 0.0 { on + 1.0 } else { on };
        self.phase = if p < 1.0 { p } else { 0.0 };
        self.wrapped = (on < 0.0 && p < 1.0).then_some(from / -step);
        v
    }
}

impl Shape {
    /// The wave at `p` of its cycle, its jumps and corners rounded for a phase moving `dt` a sample.
    #[inline]
    fn at(self, p: f64, dt: f64) -> f64 {
        match self {
            Shape::Saw => saw(p, dt),
            Shape::ReverseSaw => -saw(p, dt),
            Shape::Triangle => triangle(p, dt),
            Shape::TriSaw => 0.5 * (triangle(p, dt) + saw(p, dt)),
            Shape::Pulse(w) => {
                let w = w.clamp(0.0, 1.0);
                let naive = if p < w { 1.0 } else { -1.0 };
                // Up at 0, down at the width; its mean taken off.
                naive + blep(p, dt) - blep(frac(p + 1.0 - w), dt) - (2.0 * w - 1.0)
            }
            Shape::Sine => libm::sin(TAU * p),
        }
    }
}

/// The fraction of a phase from 0 up to 2.
#[inline]
fn frac(p: f64) -> f64 {
    if p >= 1.0 { p - 1.0 } else { p }
}

#[inline]
fn saw(p: f64, dt: f64) -> f64 {
    2.0 * p - 1.0 - blep(p, dt)
}

/// −1 at 0, 1 at a half.
#[inline]
fn triangle(p: f64, dt: f64) -> f64 {
    let naive = 1.0 - 4.0 * (p - 0.5).abs();
    // The slope turns by 8 a cycle, up at 0 and down at a half.
    naive + 8.0 * dt * (blamp(p, dt) - blamp(frac(p + 0.5), dt))
}

/// What a jump of 2 upward at phase 0 needs added, over the sample either side of it.
#[inline]
fn blep(p: f64, dt: f64) -> f64 {
    if p < dt {
        jump_after(p / dt)
    } else if p > 1.0 - dt {
        jump_before((p - 1.0) / dt)
    } else {
        0.0
    }
}

/// A jump of 2 upward, `x` of a sample ago (0 to 1).
#[inline]
fn jump_after(x: f64) -> f64 {
    x + x - x * x - 1.0
}

/// A jump of 2 upward still to come, at `x` of a sample from it (−1 to 0).
#[inline]
fn jump_before(x: f64) -> f64 {
    x * x + x + x + 1.0
}

/// What a turn of 1 a sample in the slope at phase 0 needs added.
#[inline]
fn blamp(p: f64, dt: f64) -> f64 {
    let d = if p < dt {
        p / dt
    } else if p > 1.0 - dt {
        (1.0 - p) / dt
    } else {
        return 0.0;
    };
    bend(d)
}

/// A turn of 1 a sample, `d` of a sample away, before or after (0 to 1).
#[inline]
fn bend(d: f64) -> f64 {
    let a = 1.0 - d;
    a * a * a / 6.0
}
