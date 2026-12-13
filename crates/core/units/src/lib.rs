//! Decibels to a gain or a power and back: the family's one copy (written here 2026-12-13, when
//! the library became `libs`, to replace a dozen of its own that differed in their floors and
//! in whether they went through `libm`). Through `libm`, so a number is the same on every
//! machine, as the reference files need.
//!
//! A gain is an amplitude (1.0 is 0 dB, 20 dB a decade); a power is its square (10 dB a decade).
//! The plain conversions give −∞ for zero, as the arithmetic does. The `_floored` ones never go
//! below [`FLOOR_DB`], for a level that's drawn, compared or stored and must stay finite.

#[cfg(test)]
mod tests;

/// The lowest level the floored conversions give, dB. A gain of 1e-15, or a power of 1e-30.
pub const FLOOR_DB: f64 = -300.0;

/// The gain of a level in dB: `10^(db/20)`.
pub fn db_to_gain(db: f64) -> f64 {
    libm::pow(10.0, db / 20.0)
}

/// A gain's level in dB: `20·log10(gain)`, −∞ for zero.
pub fn gain_to_db(gain: f64) -> f64 {
    20.0 * libm::log10(gain)
}

/// A gain's level in dB, never below [`FLOOR_DB`] (a gain below 1e-15, zero included, is the
/// floor). A negative gain is taken as its size.
pub fn gain_to_db_floored(gain: f64) -> f64 {
    gain_to_db(gain.abs().max(1e-15))
}

/// The power of a level in dB: `10^(db/10)`.
pub fn db_to_power(db: f64) -> f64 {
    libm::pow(10.0, db / 10.0)
}

/// A power's level in dB: `10·log10(power)`, −∞ for zero.
pub fn power_to_db(power: f64) -> f64 {
    10.0 * libm::log10(power)
}

/// A power's level in dB, never below [`FLOOR_DB`] (a power below 1e-30, zero included, is the
/// floor).
pub fn power_to_db_floored(power: f64) -> f64 {
    power_to_db(power.max(1e-30))
}
