//! The ladder as a chain's [`Stage`](dsp_control::Stage) (2026-12-23, step S10 of the family's
//! `BRIEF-lunchbox-libs.md`, for futz): its cutoff, its feedback and its drive from its settings.
//!
//! The sound goes in times the drive and comes out over it, so the drive sets how far into the curve it's
//! pushed and leaves its level about where it was. Between the two it's [`Ladder::run`], to the bit.
//!
//! - **It never sings by itself:** the feedback stops short of [`crate::SELF_OSCILLATES`], since a tone that
//!   never ends has no tail for a chain to print. An instrument that wants one calls the part.
//! - **Near the top the resonance is held down,** from all of it at 0.13 of the rate (6.2 kHz at 48) evenly to
//!   nearly none at 0.3. The part's one Newton step a sample isn't enough for a loud sound up there, and
//!   it can catch on a tone that never ends (found 2026-12-23: at 0.3 from a feedback of 0.5, at 0.2 from
//!   2.75, at 0.14 from 3.9; two steps never did). Until the part is mended.
//! - **It runs at the chain's own rate.** What folds back, and the highest cutoff, [`crate::TOP`] of the
//!   rate (14.4 kHz at 48), are both better at twice it: the crate's header has the figures at 96 kHz.
//! - It runs while it's switched out, so switching it in finds it where the sound is.

use std::f64::consts::FRAC_1_SQRT_2;

use core_units::db_to_gain;
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Kind, Mark, Memory, RAMP_S, Ramp, Scale, TAIL_DB, Unit, ring,
    samples,
};

use crate::{Ladder, TOP, coef};

#[cfg(test)]
mod tests;

/// The cutoff glides on `log2(Hz)` over this.
const GLIDE_S: f64 = 0.010;

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "ON",
        long: "Ladder in, or out and the sound left as it was",
        kind: Kind::Switch { positions: &["out", "in"], ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "cutoff",
        short: "CUTOFF",
        long: "Where the top starts to go, as a frequency (`800 Hz`): lower is darker, and steeply, 24 dB an \
               octave. It stops at three tenths of the rate, 14.4 kHz at 48",
        kind: Kind::Value {
            lo: 20.0,
            hi: 20_000.0,
            scale: Scale::Log,
            fine: 1.0 / 12.0,
            coarse: 1.0,
            unit: Unit::Hz,
        },
        default: 1_000.0,
        detent: 1_000.0,
    },
    Control {
        id: "resonance",
        short: "RES",
        long: "How much the cutoff rings: 0 is plain; 2 is vocal; near the top it whistles at the cutoff, and \
               the bass thins out as it rises. With the cutoff very high it's held down",
        kind: Kind::Value {
            lo: 0.0,
            hi: 3.9,
            scale: Scale::Linear,
            fine: 0.05,
            coarse: 0.5,
            unit: Unit::Plain,
        },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "drive",
        short: "DRIVE",
        long: "How hard the sound is pushed into the filter: below 0 it's clean; above, warmer, then thick and \
               fuzzy, at about the same loudness",
        kind: Kind::Value {
            lo: -24.0,
            hi: 24.0,
            scale: Scale::Linear,
            fine: 0.5,
            coarse: 3.0,
            unit: Unit::Db,
        },
        default: 0.0,
        detent: 0.0,
    },
];

/// The ladder's controls. Their ranges are starting figures.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The ladder's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Hz.
    pub cutoff: f64,
    /// The feedback, 0 to 3.9.
    pub resonance: f64,
    /// dB.
    pub drive: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, cutoff: 0.0, resonance: 0.0, drive: 0.0 };
        for c in CONTROLS {
            s.put(c.id, c.default);
        }
        s
    }
}

impl Settings {
    /// The value of a control, by its id.
    pub fn get(&self, id: &str) -> Option<f64> {
        Some(match id {
            "in" => f64::from(u8::from(self.on)),
            "cutoff" => self.cutoff,
            "resonance" => self.resonance,
            "drive" => self.drive,
            _ => return None,
        })
    }

    /// Sets a control by its id, held to its range. False if there's none such.
    pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
        dsp_control::find(CONTROLS, id).is_some_and(|c| self.put(id, c.clamp(v)))
    }

    /// Every control held to its range.
    pub fn held(&self) -> Settings {
        let mut s = *self;
        for c in CONTROLS {
            s.put(c.id, c.clamp(self.get(c.id).unwrap_or(c.default)));
        }
        s
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "cutoff" => self.cutoff = v,
            "resonance" => self.resonance = v,
            "drive" => self.drive = v,
            _ => return false,
        }
        true
    }
}

/// The most feedback that's sure to die away, with the cutoff at `part` of the rate: short of where noise at
/// any level was found to catch, by 0.1 to 0.5 (measured 2026-12-23).
fn most(part: f64) -> f64 {
    3.9 - 22.0 * (part.min(TOP) - 0.13)
}

/// The size of the slowest pole with its curves taken out, for `g` and feedback `k`: the four are at
/// `−1 + k^¼·e^(±jπ/4)` and `−1 − k^¼·e^(±jπ/4)` times the cutoff.
fn pole(g: f64, k: f64) -> f64 {
    let up = g * libm::pow(k, 0.25) * FRAC_1_SQRT_2;
    libm::hypot(1.0 - g + up, up) / libm::hypot(1.0 + g - up, up)
}

dsp_control::stage!(Filter, Settings);

/// The ladder in a chain, one or two channels, each on its own.
#[derive(Clone, Debug)]
pub struct Filter {
    rate: f64,
    ladder: [Ladder; 2],
    g: f64,
    /// The most feedback at that cutoff.
    most: f64,
    /// The cutoff in force, as `log2(Hz)`; the feedback; the drive, dB, and as a gain.
    lf: Ramp,
    k: Ramp,
    drive: Ramp,
    push: f64,
    on: Fade<bool>,
    sent: Settings,
    /// Nothing run yet: a setting is taken at once.
    fresh: bool,
}

impl Filter {
    /// A ladder at `rate` Hz, at its defaults (in, 1 kHz, no resonance).
    pub fn new(rate: f64) -> Filter {
        let s = Settings::default();
        let ramp = samples(RAMP_S, rate);
        Filter {
            rate,
            ladder: [Ladder::new(); 2],
            g: coef(s.cutoff, rate, 0.0),
            most: most(s.cutoff / rate),
            lf: Ramp::new(libm::log2(s.cutoff), samples(GLIDE_S, rate)),
            k: Ramp::new(s.resonance, ramp),
            drive: Ramp::new(s.drive, ramp),
            push: db_to_gain(s.drive),
            on: Fade::new(s.on, samples(FADE_S, rate)),
            sent: s,
            fresh: true,
        }
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`. One that
    /// has run nothing yet takes them at once. The cutoff glides over 10 ms, the resonance and the drive (in
    /// dB) ramp over 5, and In crossfades over 10. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        let was = std::mem::replace(&mut self.sent, s);
        let lf = libm::log2(s.cutoff);
        if self.fresh {
            self.lf.jump(lf);
            self.k.jump(s.resonance);
            self.drive.jump(s.drive);
            self.push = db_to_gain(s.drive);
            self.g = coef(s.cutoff, self.rate, 0.0);
            self.most = most(s.cutoff / self.rate);
            self.on.jump(s.on);
            return;
        }
        if s.cutoff != was.cutoff {
            self.lf.retarget(lf);
        }
        if s.resonance != was.resonance {
            self.k.retarget(s.resonance);
        }
        if s.drive != was.drive {
            self.drive.retarget(s.drive);
        }
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Filter::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every glide, ramp and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lf.done() && self.k.done() && self.drive.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set. No memory is promised: its curves make what it holds
    /// hang on how loud everything was.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        let (g, k) = (coef(s.cutoff, self.rate, 0.0), s.resonance.min(most(s.cutoff / self.rate)));
        // Four poles in one place fall far slower than one: 113 dB of one's time for 60 of theirs. And a
        // sound pushed into the curves leaves a stage only so fast, however much there is of it (at most
        // this, measured 2026-12-23, 50 Hz to 14.4 kHz).
        let pushed = libm::ceil(db_to_gain(s.drive) / g) as usize + 8;
        Facts {
            tail: ring(pole(g, k), TAIL_DB - 55.0) + pushed,
            memory: Memory::FromStart,
            // Four poles are over a sample late even wide open.
            mark: Mark::Off,
            aliasing: Aliasing::Fault,
            ..Facts::THROUGH
        }
    }

    /// One channel, in place.
    pub fn process(&mut self, x: &mut [f64]) {
        for v in x {
            [*v] = self.tick([*v]);
        }
    }

    /// Two channels, in place.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (a, b) in l.iter_mut().zip(r) {
            [*a, *b] = self.tick([*a, *b]);
        }
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C]) -> [f64; C] {
        self.fresh = false;
        if !self.lf.done() {
            let lf = self.lf.advance();
            // Landed, the frequency sent exactly, not `exp2` of its log.
            let hz = if self.lf.done() { self.sent.cutoff } else { libm::exp2(lf) };
            // Under `SELF_OSCILLATES`, where this stays, the feedback doesn't move the cutoff.
            self.g = coef(hz, self.rate, 0.0);
            self.most = most(hz / self.rate);
        }
        if !self.drive.done() {
            self.push = db_to_gain(self.drive.advance());
        }
        let k = self.k.advance().min(self.most);
        let (from, to, t) = self.on.advance();
        let mut y = x;
        for c in 0..C {
            let wet = self.ladder[c].run(x[c] * self.push, self.g, k) / self.push;
            let pick = |on: bool| if on { wet } else { x[c] };
            y[c] = if t == 1.0 { pick(to) } else { (1.0 - t) * pick(from) + t * pick(to) };
        }
        y
    }
}
