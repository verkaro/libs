//! Hard sync (2026-12-22, for lunchbox; the family's `BRIEF-lunchbox-libs.md`, step S3): an
//! oscillator that another one resets. Each time the master's cycle ends, the slave's starts again
//! from 0, wherever it was, so it keeps the master's pitch, and its own only changes the tone: the
//! tearing sound of a synced lead.
//!
//! The master is any [`crate::Osc`], and says when its cycle ended by [`crate::Osc::wrapped`]:
//!
//! ```
//! # use synth_osc::{Osc, Shape, sync::Synced};
//! # let (mut master, mut slave) = (Osc::new(0.0), Synced::new(0.0));
//! # let (low, high) = (0.01, 0.025);
//! master.next(Shape::Saw, low);
//! let heard = slave.next(Shape::Saw, high, master.wrapped());
//! ```
//!
//! **A sample late.** A reset falls between two samples, and the jump it makes is rounded over both, so
//! the one before has to wait for the one after: what [`Synced::next`] gives is [`Synced::LATENCY`]
//! sample behind the master. A mix of the two that has to line up delays the master by one.
//!
//! **Waiting also settles where each jump is.** Both ends of a sample are known before it's rounded, so a
//! pulse's edge is found where the phase met the width as both moved, and every jump the wave makes is
//! rounded once, a reset's and its own alike.
//!
//! **What folds back, at twice 48 kHz,** grows with the slave's pitch. Below 20 kHz, against the loudest
//! harmonic, the worst there is between 2 and 8 times the master's pitch, nearly always at the top of that
//! (measured 2026-12-22, by what assay's `aliasing` reads):
//!
//! | master | saw | square | triangle | sine | any of them, plainly reset |
//! |---|---|---|---|---|---|
//! | 115 Hz | −61 dB | −61 dB | −79 dB | −90 dB | −37 to −38 dB |
//! | 445 Hz | −51 | −51 | −66 | −78 | −26 |
//! | 995 Hz | −43 | −46 | −60 | −70 | −18 |
//!
//! Plainly reset is an [`Osc`] put back to 0 the sample after its master's cycle ends.
//!
//! **It has DC.** A wave cut short has a mean, and it moves with the slave's pitch: a saw's is −0.17 at 1.4
//! times the master's and −0.10 at 2.5, nothing where the two divide evenly, and near −1 for a slave far
//! slower than its master. That's the wave's own; a high-pass after it takes it out.

use std::f64::consts::TAU;

use dsp_control::{Aliasing, Facts};

use crate::{MAX_STEP, Osc, Shape, bend, jump_after, jump_before};

/// An oscillator that's reset by a master's cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Synced {
    /// Everything here is at the last sample taken, which hasn't been given out yet: where it is in its
    /// cycle, what it plays, how far it goes by the next, and when in that a master ends its cycle.
    phase: f64,
    shape: Shape,
    step: f64,
    reset: Option<f64>,
    /// Its value, with what the jumps before it need added.
    value: f64,
}

impl Synced {
    /// How many samples behind its master it is.
    pub const LATENCY: usize = 1;

    /// What a rack has to know of it. A sine folds back too, cut short.
    pub const FACTS: Facts = Facts { latency: Synced::LATENCY, aliasing: Aliasing::Fault, ..Facts::SOURCE };

    /// One that starts at `phase` of its cycle (only its fraction counts).
    pub fn new(phase: f64) -> Synced {
        // A sine that goes nowhere, so the sample before the first is silence and nothing jumps.
        Synced { phase: Osc::new(phase).phase, shape: Shape::Sine, step: 0.0, reset: None, value: 0.0 }
    }

    /// The sample before the one it's asked for (0 the first time); then on by `step` of a cycle, held to
    /// ±[`MAX_STEP`] and backward under 0, as [`Osc::next_tz`] has it. `master` is how far through that
    /// step a master ended its cycle, 0 to 1, or `None`; not a number is `None`. It's [`Osc::wrapped`], asked after the master's
    /// `next` for this same sample.
    #[inline]
    pub fn next(&mut self, shape: Shape, step: f64, master: Option<f64>) -> f64 {
        let mut gone = Gone::new(self, shape);
        if let Some(at) = self.reset {
            gone.on(at);
            gone.reset();
        }
        gone.on(1.0);
        let heard = self.value + gone.before;
        *self = Synced {
            phase: gone.phase,
            shape,
            step: step.clamp(-MAX_STEP, MAX_STEP),
            reset: master.filter(|at| !at.is_nan()).map(|at| at.clamp(0.0, 1.0)),
            value: shape.plain(gone.phase) + gone.after,
        };
        heard
    }
}

/// One sample's worth of the wave being gone through, and what its jumps and corners need added to the
/// samples at its two ends.
struct Gone {
    shape: Shape,
    /// A pulse's width at its two ends.
    widths: (f64, f64),
    step: f64,
    /// How far through it is, and where in its cycle.
    at: f64,
    phase: f64,
    before: f64,
    after: f64,
}

impl Gone {
    #[inline]
    fn new(from: &Synced, to: Shape) -> Gone {
        let held = |w: f64| w.clamp(0.0, 1.0);
        let widths = match (from.shape, to) {
            (Shape::Pulse(a), Shape::Pulse(b)) => (held(a), held(b)),
            (Shape::Pulse(a), _) => (held(a), held(a)),
            _ => (0.0, 0.0),
        };
        let (shape, step, phase) = (from.shape, from.step, from.phase);
        Gone { shape, widths, step, at: 0.0, phase, before: 0.0, after: 0.0 }
    }

    /// A pulse's width `at` of the way through: at the end, what it's going to, to the bit, so an edge is
    /// never found that the next sample doesn't have.
    #[inline]
    fn width(&self, at: f64) -> f64 {
        let (a, b) = self.widths;
        if at < 1.0 { a + at * (b - a) } else { b }
    }

    /// On to `to` of the way through, over the end of a cycle if it comes to one.
    #[inline]
    fn on(&mut self, to: f64) {
        let p = self.phase + self.step * (to - self.at);
        // As `Osc` has it: under 0 by a hair hasn't left.
        let (end, start, landed) = if p >= 1.0 {
            (1.0, 0.0, p - 1.0)
        } else if p < 0.0 && p + 1.0 < 1.0 {
            (0.0, 1.0, p + 1.0)
        } else {
            return self.within(to, p.max(0.0));
        };
        let over = (self.at + (end - self.phase) / self.step).clamp(self.at, to);
        self.within(over, end);
        self.leap(start);
        self.within(to, landed);
    }

    /// The master's: back to the start of the cycle.
    #[inline]
    fn reset(&mut self) {
        self.leap(0.0);
    }

    /// On to `to` of the way through and `phase` of the cycle, with no end of a cycle between, past the
    /// corner or the edge inside it if that's between.
    #[inline]
    fn within(&mut self, to: f64, phase: f64) {
        let (from, start) = (self.at, self.phase);
        (self.at, self.phase) = (to, phase);
        // The jump, the turn, and how far the phase is past the place it happens, at each end.
        let (jump, turn, was, is) = match self.shape {
            Shape::Triangle | Shape::TriSaw if (start < 0.5) != (phase < 0.5) => {
                let whole = if self.shape == Shape::Triangle { 8.0 } else { 4.0 };
                (0.0, -whole * self.step.abs(), start - 0.5, phase - 0.5)
            }
            Shape::Pulse(_) => {
                let (w, v) = (self.width(from), self.width(to));
                match (high(start, w), high(phase, v)) {
                    (true, false) => (-2.0, 0.0, start - w, phase - v),
                    (false, true) => (2.0, 0.0, start - w, phase - v),
                    _ => return,
                }
            }
            _ => return,
        };
        let part = if was == is { 0.0 } else { (was / (was - is)).clamp(0.0, 1.0) };
        self.add(from + part * (to - from), jump, turn);
    }

    /// To `phase` of the cycle, at once.
    #[inline]
    fn leap(&mut self, phase: f64) {
        let shape = match self.shape {
            Shape::Pulse(_) => Shape::Pulse(self.width(self.at)),
            shape => shape,
        };
        let jump = shape.plain(phase) - shape.plain(self.phase);
        let turn = (shape.slope(phase) - shape.slope(self.phase)) * self.step;
        self.phase = phase;
        self.add(self.at, jump, turn);
    }

    /// A jump of `jump` in the value and a turn of `turn` a sample in its slope, `at` of the way through.
    #[inline]
    fn add(&mut self, at: f64, jump: f64, turn: f64) {
        self.before += 0.5 * jump * jump_before(-at) + turn * bend(at);
        self.after += 0.5 * jump * jump_after(1.0 - at) + turn * bend(1.0 - at);
    }
}

/// Whether a pulse of width `w` is high at `p`, 0 to 1, where 1 is the end of a cycle and not the start of
/// the next.
#[inline]
fn high(p: f64, w: f64) -> bool {
    p < w || w >= 1.0
}

impl Shape {
    /// The wave at `p` of its cycle with nothing rounded, `p` as [`high`] has it.
    #[inline]
    fn plain(self, p: f64) -> f64 {
        let saw = 2.0 * p - 1.0;
        let triangle = 1.0 - 4.0 * (p - 0.5).abs();
        match self {
            Shape::Saw => saw,
            Shape::ReverseSaw => -saw,
            Shape::Triangle => triangle,
            Shape::TriSaw => 0.5 * (triangle + saw),
            Shape::Pulse(w) => {
                let w = w.clamp(0.0, 1.0);
                (if high(p, w) { 1.0 } else { -1.0 }) - (2.0 * w - 1.0)
            }
            Shape::Sine => libm::sin(TAU * p),
        }
    }

    /// How fast it climbs there, a cycle.
    #[inline]
    fn slope(self, p: f64) -> f64 {
        let triangle = if p < 0.5 { 4.0 } else { -4.0 };
        match self {
            Shape::Saw => 2.0,
            Shape::ReverseSaw => -2.0,
            Shape::Triangle => triangle,
            Shape::TriSaw => 0.5 * triangle + 1.0,
            Shape::Pulse(_) => 0.0,
            Shape::Sine => TAU * libm::cos(TAU * p),
        }
    }
}
