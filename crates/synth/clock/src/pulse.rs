//! A trigger: high for a set time, once it's fired.

use dsp_control::{Control, Kind, Law, Scale, Shows, Unit};

/// A trigger's length where nothing else is said, in octaves of a second: 1 ms. A starting figure.
pub const LENGTH: f64 = -9.965_784_284_662_087;

/// A trigger's maker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pulse {
    rate: f64,
    /// Samples still to be high.
    left: u64,
}

impl Pulse {
    /// Low, to run at `rate` samples a second.
    pub fn new(rate: f64) -> Pulse {
        Pulse { rate, left: 0 }
    }

    /// How many samples a `length` is. Not a number is a sample; more than there are is as many as there are.
    #[inline]
    fn samples(&self, length: f64) -> u64 {
        (libm::exp2(length) * self.rate).round().max(1.0) as u64
    }

    /// What a rack has to know of one fired for `length`: it goes on after the sample that fired it.
    pub fn facts(&self, length: f64) -> dsp_control::Facts {
        dsp_control::Facts { tail: self.samples(length) as usize - 1, ..dsp_control::Facts::SOURCE }
    }

    /// The next sample, 1 while it's high and 0 after. `fire` starts it, in this sample; `length`, in
    /// octaves of a second, is how long it lasts, to the nearest sample and never less than one. It's
    /// read only when it's fired, so one that's out keeps its length.
    ///
    /// Fired again while it's still high, it lasts its whole length from there, and doesn't go low in
    /// between: what follows sees one longer gate, not two.
    #[inline]
    pub fn next(&mut self, fire: bool, length: f64) -> f64 {
        if fire {
            self.left = self.samples(length);
        }
        if self.left == 0 {
            return 0.0;
        }
        self.left -= 1;
        1.0
    }
}

const CONTROLS: &[Control] = &[Control {
    id: "length",
    short: "LENGTH",
    long: "How long each trigger stays high, as a time (`1 ms`, `50 ms`): short to strike something, \
           long to hold an envelope open. One longer than the gap to the next runs into it, and the two \
           are one",
    kind: Kind::Value {
        lo: LENGTH,
        hi: 3.0, // 8 s
        scale: Scale::Linear,
        fine: 0.01,
        coarse: 0.5,
        unit: Unit::Dial(Law { shows: Shows::Seconds, value: libm::exp2, dial: libm::log2 }),
    },
    default: LENGTH,
    detent: LENGTH,
}];

/// A pulse's controls. Its length's value is in octaves of a second, as [`Pulse::next`] takes it.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
