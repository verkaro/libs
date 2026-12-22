//! A voltage-controlled amplifier: a sound's level set by a control signal, by a law.

use core_units::db_to_gain;
use dsp_control::{Control, Kind, Scale, Unit};

/// How a control signal, 0 to 1, becomes a gain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Law {
    /// The gain is the control signal: closed at 0 and under, whole at 1, louder past it.
    Linear,
    /// The control signal is decibels: whole at 1 and past it, `span_db` down just above 0, and
    /// closed at 0. That last step, from `span_db` down to nothing, is a jump, so a short span
    /// can be heard to shut.
    Exp { span_db: f64 },
}

/// [`Law::Exp`]'s span where nothing else is said, dB. A starting figure.
pub const SPAN_DB: f64 = 60.0;

/// A VCA. It keeps no state: the gain is the control signal's now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vca {
    law: Law,
    bleed: f64,
}

impl Vca {
    /// By `law`, with `bleed` added to its gain always, so that above 0 it never closes.
    pub fn new(law: Law, bleed: f64) -> Vca {
        Vca { law, bleed }
    }

    /// The gain at a control signal of `cv`. Not a number is closed.
    #[inline]
    pub fn gain(&self, cv: f64) -> f64 {
        let g = match self.law {
            Law::Linear => cv.max(0.0),
            Law::Exp { span_db } if cv > 0.0 => db_to_gain(span_db * (cv.min(1.0) - 1.0)),
            Law::Exp { .. } => 0.0,
        };
        g + self.bleed
    }

    /// `x` at the level `cv` sets.
    #[inline]
    pub fn run(&self, x: f64, cv: f64) -> f64 {
        x * self.gain(cv)
    }
}

const LAW: &[&str] = &["linear", "exponential"];

const CONTROLS: &[Control] = &[
    Control {
        id: "law",
        short: "LAW",
        long: "How the level follows the control signal: linear, in step with it, best for tremolo and \
               for mixing control signals; exponential, in decibels, so a steady fall sounds like a \
               steady fade",
        kind: Kind::Switch { positions: LAW, ratios: false },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "span",
        short: "SPAN",
        long: "How far the exponential law fades before it shuts: more makes the fade fall faster and \
               end quieter. The linear law doesn't use it",
        kind: Kind::Value {
            lo: 20.0,
            hi: 120.0,
            scale: Scale::Linear,
            fine: 1.0,
            coarse: 10.0,
            unit: Unit::Db,
        },
        default: SPAN_DB,
        detent: SPAN_DB,
    },
    Control {
        id: "bleed",
        short: "BLEED",
        long: "How much sound always gets through, even when the control signal is at nothing, as a \
               part of full level: 0 shuts completely, 0.01 leaves it 40 dB down",
        kind: Kind::Value {
            lo: 0.0,
            hi: 1.0,
            scale: Scale::Linear,
            fine: 0.001,
            coarse: 0.01,
            unit: Unit::Plain,
        },
        default: 0.0,
        detent: 0.0,
    },
];

/// A VCA's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
