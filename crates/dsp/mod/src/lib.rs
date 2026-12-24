//! Modulation: a sound moved by a wave (2026-12-24, for futz; `BRIEF-futz-modulation.md`, steps M2, M4
//! and M5). A chorus and an ensemble, the two that solana had, moved here from its engine; and a vibrato, a
//! tremolo, a ring modulator, a flanger and a phaser.
//!
//! The first two have two layers, on the same code:
//!
//! - [`parts`]: what solana calls, at its own figures, its LFOs counted up a sample at a time. Moved with
//!   every operation in its order, so its sound is the same to the bit.
//! - [`chorus`] and [`ensemble`]: the units, for a chain, with those figures as controls. Their LFOs are
//!   worked out from the sample's number ([`dsp_control::lfo::Lfo`]), so a part of a file has the whole's
//!   sweep. At their defaults they give what the parts give when both are fed the same places.
//!
//! The rest are units alone:
//!
//! - [`vibrato`]: the pitch goes up and down, by a depth in cents.
//! - [`tremolo`]: the level goes up and down, on both sides together or one after the other.
//! - [`ring`]: the sound times a tone, so every frequency becomes two others.
//! - [`flanger`]: the sound with itself a moment late, the moment moving: a comb of notches, evenly spaced.
//! - [`phaser`]: the sound with itself turned round by all-passes: a few notches, spread by ear.
//!
//! What they share, beyond `specs/shared.md`:
//!
//! - **What moves a delay is slow:** half a second, in a straight line, since it bends the pitch while it
//!   lasts. A rate glides over 10 ms, but for the vibrato's, which moves its delay.
//! - **Where a wave starts is drawn from the seed,** the first two's by the numbers solana draws its own by.
//! - **Live-safe.** Nothing allocates once a unit is made.
//!
//! Every transcendental goes through `libm` and there's no `mul_add`, so the bits are the same on every
//! machine.

mod blend;
pub mod chorus;
pub mod ensemble;
pub mod flanger;
pub mod parts;
pub mod phaser;
pub mod ring;
#[cfg(test)]
mod specs;
#[cfg(test)]
mod testing;
pub mod tremolo;
pub mod vibrato;

/// How long a change of what moves a delay takes, seconds.
const DELAY_SECS: f64 = 0.5;

/// What the LFOs' starts are drawn by: solana's own numbers for them (its `lib.rs`), so one seed starts
/// both alike.
const SLOW_START: u64 = 12;
const FAST_START: u64 = 13;
const CHORUS_START: u64 = 14;
/// And the rest's.
const VIBRATO_START: u64 = 16;
const TREMOLO_START: u64 = 17;
const RING_START: u64 = 18;
const FLANGER_START: u64 = 19;
const PHASER_START: u64 = 20;

/// Where in its cycle an LFO starts, 0 up to 1.
fn start(seed: u64, which: u64) -> f64 {
    core_rng::draw(seed, which, 0, 0)
}

/// What goes round and round, dying away, would sink into denormals, which are slow to reckon with
/// (`specs/shared.md`).
#[inline]
fn settle(v: f64) -> f64 {
    if v.abs() < 1e-200 { 0.0 } else { v }
}

/// The part of a unit's `Settings` that's the same for every one, from its `CONTROLS`, and its own `get`
/// and `put`.
macro_rules! by_id {
    () => {
        impl Settings {
            /// Sets a control by its id, held to its range. False if there's none such.
            pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
                match dsp_control::find(CONTROLS, id) {
                    Some(c) => self.put(id, c.clamp(v)),
                    None => false,
                }
            }

            /// Every control held to its range.
            pub fn held(&self) -> Settings {
                let mut s = *self;
                for c in CONTROLS {
                    let v = s.get(c.id).unwrap_or(c.default);
                    s.put(c.id, c.clamp(v));
                }
                s
            }
        }
    };
}
use by_id;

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
