//! A synth's contours (2026-12-14, for mogi): [`Contour`], an attack, decay, sustain and
//! release in the curves a capacitor charging and draining makes; [`Glide`], the same lag on a
//! pitch; [`slope`], a function generator: a slew, an envelope or an LFO, by its mode;
//! [`keys`], a one-voice keyboard: which held key sounds, and when the contours start again;
//! and [`keyer`], an organ key's fade in and out.
//!
//! **What a time means.** A curve that only approaches its end has no length of its own, so:
//!
//! - an attack's time is from nothing to full (it aims past full, at [`OVERSHOOT`], and stops
//!   there);
//! - a decay's, a release's and a glide's is to cover 99 parts in 100 of the way.
//!
//! Where an instrument's figures mean something else, its player converts. [`slope`]'s header says
//! what its times mean, which may move every sample.
//!
//! Times are turned into steps when they're set, through `libm`; a sample is then plain
//! arithmetic, the same bits on every machine at any block size. Nothing allocates, so it all
//! may run on JACK's thread.
//!
//! Written here, not moved.

pub mod keyer;
#[cfg(test)]
mod keyer_tests;
pub mod keys;
pub mod slope;
#[cfg(test)]
mod slope_tests;
#[cfg(test)]
mod tests;

/// What an attack aims for, so that it arrives at 1 still climbing.
pub const OVERSHOOT: f64 = 1.3;

/// Time constants in "99 parts in 100": ln 100.
const COVER: f64 = 4.605_170_185_988_092;

/// The part of the way left that a sample covers, for a time constant of `tau` seconds.
fn step(tau: f64, rate: f64) -> f64 {
    let n = tau * rate;
    if n > 0.0 { -libm::expm1(-1.0 / n) } else { 1.0 }
}

/// A contour's four settings as steps a sample: worked out when a knob moves, not every sample.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    attack: f64,
    decay: f64,
    sustain: f64,
    release: f64,
}

impl Steps {
    /// Times in seconds, `sustain` 0 to 1, at `rate` samples a second.
    pub fn new(attack: f64, decay: f64, sustain: f64, release: f64, rate: f64) -> Steps {
        // From 0 toward OVERSHOOT, 1 is reached after ln(O / (O − 1)) time constants.
        let climb = libm::log(OVERSHOOT / (OVERSHOOT - 1.0));
        Steps {
            attack: step(attack / climb, rate),
            decay: step(decay / COVER, rate),
            sustain: sustain.clamp(0.0, 1.0),
            release: step(release / COVER, rate),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Rest,
    Attack,
    /// Toward the sustain, and held there.
    Decay,
    Release,
}

/// One contour's level, 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Contour {
    level: f64,
    stage: Stage,
}

impl Contour {
    /// Starts the attack, from wherever the level is.
    pub fn trigger(&mut self) {
        self.stage = Stage::Attack;
    }

    /// Lets go: the release, from wherever the level is.
    pub fn release(&mut self) {
        if self.stage != Stage::Rest {
            self.stage = Stage::Release;
        }
    }

    /// At nothing, at once.
    pub fn reset(&mut self) {
        *self = Contour::default();
    }

    pub fn level(&self) -> f64 {
        self.level
    }

    /// Whether it has finished: nothing sounding through it.
    pub fn at_rest(&self) -> bool {
        self.stage == Stage::Rest
    }

    /// The next sample's level.
    #[inline]
    pub fn advance(&mut self, s: &Steps) -> f64 {
        match self.stage {
            Stage::Rest => {}
            Stage::Attack => {
                self.level += s.attack * (OVERSHOOT - self.level);
                if self.level >= 1.0 {
                    (self.level, self.stage) = (1.0, Stage::Decay);
                }
            }
            Stage::Decay => {
                self.level += s.decay * (s.sustain - self.level);
                if (self.level - s.sustain).abs() < 1e-9 {
                    self.level = s.sustain;
                }
            }
            Stage::Release => {
                self.level -= s.release * self.level;
                // −120 dB: done.
                if self.level < 1e-6 {
                    (self.level, self.stage) = (0.0, Stage::Rest);
                }
            }
        }
        self.level
    }
}

/// A value (a pitch in octaves) lagging after where it's sent.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    at: f64,
    step: f64,
}

impl Glide {
    /// At `value`, with no glide.
    pub fn new(value: f64) -> Glide {
        Glide { at: value, step: 1.0 }
    }

    /// A glide of `secs` (0 for none) at `rate`.
    pub fn set(&mut self, secs: f64, rate: f64) {
        self.step = step(secs / COVER, rate);
    }

    /// There at once.
    pub fn jump(&mut self, value: f64) {
        self.at = value;
    }

    /// The next sample's value on the way to `target`.
    #[inline]
    pub fn advance(&mut self, target: f64) -> f64 {
        self.at += self.step * (target - self.at);
        if (target - self.at).abs() < 1e-9 {
            self.at = target;
        }
        self.at
    }
}
