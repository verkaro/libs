//! A random value that moves to the next one, not jumps.

use dsp_control::Control;
use synth_env::slope::{self, Curve, Slope};

use crate::Stored;
use crate::stored::SPREAD;

/// A [`Stored`] value followed by an exponential [`Slope`]: quick to set off at each edge, easing in to
/// where it's going. With a time longer than the edges are apart it never arrives, and wanders in a
/// smaller range.
#[derive(Clone, Copy, Debug)]
pub struct Fluctuating {
    target: Stored,
    slew: Slope,
}

impl Fluctuating {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    /// At 0, until its first edge, to run at `rate` samples a second.
    pub fn new(seed: u64, voice: u64, rate: f64) -> Fluctuating {
        let slew = Slope::new(slope::Mode::Slew, Curve::Exp, Curve::Exp, rate);
        Fluctuating { target: Stored::new(seed, voice), slew }
    }

    /// The next sample. `edge` and `spread` are [`Stored::next`]'s. `time`, in octaves of a second, is how
    /// long it takes to go 99 parts in 100 of the way, and may move every sample.
    #[inline]
    pub fn next(&mut self, edge: bool, spread: f64, time: f64) -> f64 {
        let target = self.target.next(edge, spread);
        self.slew.next(target, 0.0, time, time).level
    }
}

const CONTROLS: &[Control] = &[
    slope::time(
        "time",
        "TIME",
        "How long it takes to reach each new value, as a time (`50 ms`, `2 s`): short is a step with its \
         corner taken off, long a slow wandering that never quite arrives",
        -1.32, // 400 ms
    ),
    SPREAD,
];

/// A fluctuating value's controls. The time's range is [`slope::controls`]'; its 400 ms is a starting
/// figure.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
