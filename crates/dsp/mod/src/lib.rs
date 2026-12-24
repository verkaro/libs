//! Modulation: a sound moved by a slow wave (2026-12-24, for futz; `BRIEF-futz-modulation.md`, step M2).
//! So far the two that solana had, moved here from its engine: a chorus and an ensemble. The flanger,
//! phaser, vibrato, tremolo and ring are to come (steps M4 and M5).
//!
//! Two layers, on the same code:
//!
//! - [`parts`]: what solana calls, at its own figures, its LFOs counted up a sample at a time. Moved with
//!   every operation in its order, so its sound is the same to the bit.
//! - [`chorus`] and [`ensemble`]: the units, for a chain, with those figures as controls. Their LFOs are
//!   worked out from the sample's number ([`dsp_control::lfo::Lfo`]), so a part of a file has the whole's
//!   sweep. At their defaults they give what the parts give when both are fed the same places.
//!
//! What they share, beyond `specs/shared.md`:
//!
//! - **What moves a delay is slow:** half a second, in a straight line, since it bends the pitch while it
//!   lasts. A rate glides over 10 ms.
//! - **Where a sweep starts is drawn from the seed,** by the numbers solana draws its own by.
//! - **Live-safe.** Nothing allocates once a unit is made.
//!
//! Every transcendental goes through `libm` and there's no `mul_add`, so the bits are the same on every
//! machine.

mod blend;
pub mod chorus;
pub mod ensemble;
pub mod parts;
#[cfg(test)]
mod testing;

/// How long a change of what moves a delay takes, seconds.
const DELAY_SECS: f64 = 0.5;

/// What the LFOs' starts are drawn by: solana's own numbers for them (its `lib.rs`), so one seed starts
/// both alike.
const SLOW_START: u64 = 12;
const FAST_START: u64 = 13;
const CHORUS_START: u64 = 14;

/// Where in its cycle an LFO starts, 0 up to 1.
fn start(seed: u64, which: u64) -> f64 {
    core_rng::draw(seed, which, 0, 0)
}

/// Rows of a unit's control list.
mod row {
    use dsp_control::{Control, Kind, Scale, Shows, Unit};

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

    pub const fn mix(long: &'static str, default: f64) -> Control {
        let unit = Unit::itself(Shows::Percent);
        value(["mix", "MIX", long], (0.0, 100.0), Scale::Linear, (1.0, 10.0), unit, default)
    }
}
