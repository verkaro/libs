//! A mixer: signals added, each at a level. Sounds or control signals, it's the same sum.

use dsp_control::{Control, Kind, Scale, Unit};

/// Each input at its level, added. An input without a level, or a level without an input, isn't
/// counted. The sum isn't held to ±1.
#[inline]
pub fn mix(levels: &[f64], inputs: &[f64]) -> f64 {
    levels.iter().zip(inputs).fold(0.0, |sum, (l, x)| sum + l * x)
}

const CONTROLS: &[Control] = &[Control {
    id: "level",
    short: "LEVEL",
    long: "How much of this input goes into the mix: 1 is all of it, 0.5 is 6 dB down, 0 is none",
    kind: Kind::Value { lo: 0.0, hi: 1.0, scale: Scale::Linear, fine: 0.01, coarse: 0.1, unit: Unit::Plain },
    default: 1.0,
    detent: 1.0,
}];

/// The controls of one of a mixer's inputs.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
