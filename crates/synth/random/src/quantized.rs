//! A random one of so many levels at each edge.

use dsp_control::{Control, Kind, Scale, Unit};

use crate::Stored;
use crate::stored::SPREAD;

/// A [`Stored`] value rounded to the nearest of its levels, which are evenly apart from −1 to 1.
///
/// The top level and the bottom are rounded to from one side only, so with an even spread each comes
/// half as often as one between them: of three levels, a quarter, a half and a quarter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quantized {
    /// How many. 1, or 0, is only the middle: always 0.
    pub levels: u32,
    stored: Stored,
    value: f64,
}

impl Quantized {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    /// At 0, until its first edge, even where 0 isn't one of its levels.
    pub fn new(levels: u32, seed: u64, voice: u64) -> Quantized {
        Quantized { levels, stored: Stored::new(seed, voice), value: 0.0 }
    }

    /// The next sample, as [`Stored::next`].
    #[inline]
    pub fn next(&mut self, edge: bool, spread: f64) -> f64 {
        let x = self.stored.next(edge, spread);
        if edge {
            self.value = nearest(x, self.levels);
        }
        self.value
    }
}

fn nearest(x: f64, levels: u32) -> f64 {
    if levels < 2 {
        return 0.0;
    }
    let steps = f64::from(levels - 1);
    let k = ((x + 1.0) * 0.5 * steps).round();
    (2.0 * k - steps) / steps
}

const CONTROLS: &[Control] = &[
    Control {
        id: "levels",
        short: "LEVELS",
        long: "How many different values there are to land on, evenly apart from bottom to top: 2 is one or \
               the other, 5 a handful that's soon familiar, 64 nearly smooth",
        kind: Kind::Value {
            lo: 2.0,
            hi: 64.0,
            scale: Scale::Linear,
            fine: 1.0,
            coarse: 4.0,
            unit: Unit::Plain,
        },
        default: 8.0,
        detent: 8.0,
    },
    SPREAD,
];

/// A quantized value's controls. The range of levels and the 8 are starting figures.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
