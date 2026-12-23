//! The wavefolder as a chain's [`Stage`](dsp_control::Stage) (2026-12-23, step S10 of the family's
//! `BRIEF-lunchbox-libs.md`, for futz): its curve, its gain and its bias from its settings.
//!
//! What it gives is [`Fold::run`]'s, to the bit.
//!
//! - **It says it isn't late.** It's half a sample late ([`Fold::LATENCY`]), and a chain counts whole ones:
//!   of the two as near, 0, so nothing taken off can bring a sound in before it began. The other half
//!   sample is its tail.
//! - **It runs at the chain's own rate.** A triangle folds back 12 dB or so less at twice it.
//! - A bias on a sound leaves DC, which is the wave's own: a high-pass goes after it.

use dsp_control::{Aliasing, Control, FADE_S, Facts, Fade, Kind, Mark, Memory, RAMP_S, Ramp, samples};

use crate::{CONTROLS as PART, Curve, Fold, Place};

#[cfg(test)]
mod tests;

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "ON",
        long: "Folder in, or out and the sound left as it was",
        kind: Kind::Switch { positions: &["out", "in"], ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    PART[0],
    PART[1],
    PART[2],
];

/// The folder's controls: In, and the part's own ([`crate::controls`]).
pub fn controls() -> &'static [Control] {
    CONTROLS
}

const CURVES: [Curve; 2] = [Curve::Tri, Curve::Sine];

/// The folder's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub curve: Curve,
    pub gain: f64,
    pub bias: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, curve: Curve::Tri, gain: 0.0, bias: 0.0 };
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
            "curve" => self.curve as usize as f64,
            "gain" => self.gain,
            "bias" => self.bias,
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
            "curve" => self.curve = CURVES[(v as usize).min(CURVES.len() - 1)],
            "gain" => self.gain = v,
            "bias" => self.bias = v,
            _ => return false,
        }
        true
    }
}

dsp_control::stage!(Folder, Settings);

/// The wavefolder in a chain, one or two channels, each on its own.
#[derive(Clone, Debug)]
pub struct Folder {
    folds: [Fold; 2],
    curve: Fade<Curve>,
    gain: Ramp,
    bias: Ramp,
    on: Fade<bool>,
    sent: Settings,
    /// Nothing run yet: a setting is taken at once.
    fresh: bool,
}

impl Folder {
    /// A folder at `rate` Hz, at its defaults (in, triangle, a gain of 1).
    pub fn new(rate: f64) -> Folder {
        let s = Settings::default();
        let (ramp, fade) = (samples(RAMP_S, rate), samples(FADE_S, rate));
        Folder {
            folds: [Fold::new(s.curve); 2],
            curve: Fade::new(s.curve, fade),
            gain: Ramp::new(s.gain, ramp),
            bias: Ramp::new(s.bias, ramp),
            on: Fade::new(s.on, fade),
            sent: s,
            fresh: true,
        }
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`. One that
    /// has run nothing yet takes them at once. The gain and the bias ramp over 5 ms; the curve and In
    /// crossfade over 10. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        let was = std::mem::replace(&mut self.sent, s);
        if self.fresh {
            self.gain.jump(s.gain);
            self.bias.jump(s.bias);
            self.curve.jump(s.curve);
            self.on.jump(s.on);
            return;
        }
        if s.gain != was.gain {
            self.gain.retarget(s.gain);
        }
        if s.bias != was.bias {
            self.bias.retarget(s.bias);
        }
        self.curve.set(s.curve);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Folder::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.gain.done() && self.bias.done() && self.curve.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        // How loud a sound is where it first reaches 1, a triangle's corner. A sine's still straight enough.
        let room = 1.0 - s.bias.abs();
        let mark = if s.gain == 0.0 || room <= 0.0 {
            Mark::Off
        } else {
            Mark::Above(core_units::gain_to_db_floored(room / s.gain))
        };
        Facts { tail: 1, memory: Memory::Short(1), mark, aliasing: Aliasing::Effect, ..Facts::THROUGH }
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
        let (gain, bias) = (self.gain.advance(), self.bias.advance());
        let (old, new, part) = self.curve.advance();
        let (from, to, t) = self.on.advance();
        let mut y = x;
        for c in 0..C {
            let fold = &mut self.folds[c];
            let mut other = fold.by(old);
            *fold = fold.by(new);
            let mut wet = fold.run(x[c], gain, bias);
            if part < 1.0 {
                wet = (1.0 - part) * other.run(x[c], gain, bias) + part * wet;
            }
            let pick = |on: bool| if on { wet } else { x[c] };
            y[c] = if t == 1.0 { pick(to) } else { (1.0 - t) * pick(from) + t * pick(to) };
        }
        y
    }
}

impl Fold {
    /// This one going on by `curve`: at the same place, which isn't the curve's to say.
    #[inline]
    fn by(&self, curve: Curve) -> Fold {
        if curve == self.curve {
            return *self;
        }
        let at = |p: Place| Place { last: p.last, known: None };
        Fold { curve, sound: at(self.sound), rest: at(self.rest) }
    }
}
