//! Every so many of a clock's edges.

use dsp_control::{Control, Kind, Scale, Unit};

/// A clock's divider. Both numbers may change as it runs: it goes on counting from its last reset, so
/// one put back to what it was falls where it would have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Divide {
    /// One edge in this many goes through. 0 is as 1: all of them.
    pub every: u32,
    /// How many edges go by before the first that does. As many as `every` is as none.
    pub offset: u32,
    count: u64,
}

impl Divide {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    pub fn new(every: u32, offset: u32) -> Divide {
        Divide { every, offset, count: 0 }
    }

    /// The next edge is the first. Called before [`Divide::next`] in the same sample, that one's is.
    pub fn reset(&mut self) {
        self.count = 0;
    }

    /// The next sample: whether the clock's edge, if it has one here, goes through.
    #[inline]
    pub fn next(&mut self, edge: bool) -> bool {
        if !edge {
            return false;
        }
        let every = u64::from(self.every.max(1));
        let through = self.count % every == u64::from(self.offset) % every;
        self.count += 1;
        through
    }
}

const fn count(
    id: &'static str,
    short: &'static str,
    long: &'static str,
    (lo, hi): (f64, f64),
    default: f64,
) -> Control {
    let kind = Kind::Value { lo, hi, scale: Scale::Linear, fine: 1.0, coarse: 4.0, unit: Unit::Plain };
    Control { id, short, long, kind, default, detent: default }
}

const CONTROLS: &[Control] = &[
    count(
        "every",
        "EVERY",
        "How many of the clock's beats make one here: 2 is half as fast, 4 a quarter, 1 lets them all \
         through",
        (1.0, 64.0),
        2.0,
    ),
    count(
        "offset",
        "OFFSET",
        "How many beats go by before the first one that counts: 0 starts with the clock, and 2 where \
         every is 4 puts it on the third beat, a backbeat",
        (0.0, 63.0),
        0.0,
    ),
];

/// A divider's controls: whole numbers, as they are.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
