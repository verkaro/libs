//! Rows of a unit's control list, for one whose back-to-the-middle is its default. Moved here from
//! `dsp-mod` 2027-01-02, for `dsp-echo`; `dsp-eq` had the same two.

use crate::{Control, Kind, Scale, Shows, Unit};

/// A switch, by its positions' names.
pub const fn switch(
    id: &'static str,
    short: &'static str,
    long: &'static str,
    positions: &'static [&'static str],
    default: f64,
) -> Control {
    Control { id, short, long, kind: Kind::Switch { positions, ratios: false }, default, detent: default }
}

/// A value from `lo` to `hi`, its steps `fine` and `coarse`.
pub const fn value(
    [id, short, long]: [&'static str; 3],
    (lo, hi): (f64, f64),
    scale: Scale,
    (fine, coarse): (f64, f64),
    unit: Unit,
    default: f64,
) -> Control {
    Control {
        id,
        short,
        long,
        kind: Kind::Value { lo, hi, scale, fine, coarse, unit },
        default,
        detent: default,
    }
}

/// How much of what's made is in what's heard, in percent.
pub const fn mix(long: &'static str, default: f64) -> Control {
    let unit = Unit::itself(Shows::Percent);
    value(["mix", "MIX", long], (0.0, 100.0), Scale::Linear, (1.0, 10.0), unit, default)
}
