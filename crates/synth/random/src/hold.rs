//! A signal's value, kept.

use dsp_control::{Control, Kind};
use synth_clock::Edge;

/// When a signal is let through.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// In the sample where the gate goes high, and no other: a sample and hold.
    #[default]
    Sample,
    /// All the while the gate is high: a track and hold.
    Track,
}

/// Sample and hold, or track and hold. The mode may change as it runs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hold {
    pub mode: Mode,
    gate: Edge,
    held: f64,
}

impl Hold {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    /// Holding 0.
    pub fn new(mode: Mode) -> Hold {
        Hold { mode, ..Hold::default() }
    }

    /// The next sample: `x`, if it's let through here, or what was last. `gate` is read as [`Edge`] does.
    /// An `x` that isn't a finite number is never taken, since it would be held.
    #[inline]
    pub fn next(&mut self, x: f64, gate: f64) -> f64 {
        let rose = self.gate.next(gate).rose.is_some();
        let open = match self.mode {
            Mode::Sample => rose,
            Mode::Track => self.gate.high(),
        };
        if open && x.is_finite() {
            self.held = x;
        }
        self.held
    }
}

const CONTROLS: &[Control] = &[Control {
    id: "mode",
    short: "MODE",
    long: "What the gate does: sample takes the signal's value at the moment the gate starts and keeps it \
           until the next, which makes steps of anything; track lets the signal through while the gate is \
           held, and keeps the last of it when it's let go",
    kind: Kind::Switch { positions: &["sample", "track"], ratios: false },
    default: 0.0,
    detent: 0.0,
}];

/// A hold's controls. Its positions are in [`Mode`]'s order.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
