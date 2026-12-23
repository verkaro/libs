//! A random value at each edge, kept until the next.

use core_rng::draw;
use dsp_control::{Control, Kind, Scale, Unit};

/// What a value's draw is numbered, `core_rng::draw`'s `what`. A `synth_clock::Stepper`'s is another.
const VALUE: u64 = 0;

/// Random values, −1 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stored {
    seed: u64,
    voice: u64,
    /// Edges so far.
    count: u64,
    value: f64,
}

impl Stored {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    /// At 0, until its first edge.
    pub fn new(seed: u64, voice: u64) -> Stored {
        Stored { seed, voice, count: 0, value: 0.0 }
    }

    /// The next sample: a new value if there's an `edge` here, and what it was if not.
    ///
    /// `spread`, 0 to 1, is how the values lie. At 0 any is as likely as any other; toward 1 they gather
    /// about 0, and one far out is rarer. The part of them nearer 0 than `a` is `a^(1/(1 + 4·spread))`: a
    /// half are within 0.5 at 0, within 0.13 at a half, and within 0.03 at 1. A starting shape.
    #[inline]
    pub fn next(&mut self, edge: bool, spread: f64) -> f64 {
        if edge {
            let w = 2.0 * draw(self.seed, self.voice, self.count, VALUE) - 1.0;
            self.value = shape(w, spread);
            self.count += 1;
        }
        self.value
    }
}

/// An even draw, −1 to 1, gathered about 0. A spread that isn't a number is none.
fn shape(w: f64, spread: f64) -> f64 {
    let spread = if spread > 0.0 { spread.min(1.0) } else { 0.0 };
    libm::pow(w.abs(), 1.0 + 4.0 * spread).copysign(w)
}

/// The control the three random parts share.
pub(crate) const SPREAD: Control = Control {
    id: "spread",
    short: "SPREAD",
    long: "How the random values lie: at 0 anywhere in the range is as likely as anywhere else; turned up, \
           most are small and a large one is a surprise",
    kind: Kind::Value { lo: 0.0, hi: 1.0, scale: Scale::Linear, fine: 0.01, coarse: 0.1, unit: Unit::Plain },
    default: 0.0,
    detent: 0.0,
};

const CONTROLS: &[Control] = &[SPREAD];

/// A stored value's controls. The seed and the voice are the player's to give.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
