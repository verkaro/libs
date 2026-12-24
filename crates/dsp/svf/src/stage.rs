//! The filter as a chain's [`Stage`](dsp_control::Stage) (2026-12-23, step S10 of the family's
//! `BRIEF-lunchbox-libs.md`, for futz): one way out of an [`Svf`], its cutoff and Q from its settings.
//!
//! What it gives is that way out as [`Svf::run`] has it, to the bit, so a band at a Q of 10 is 20 dB up at
//! its centre, as the low and the high are at the cutoff. It runs while it's switched out, so switching it
//! in finds it where the sound is.

use std::f64::consts::PI;

use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Kind, MEMORY_DB, Mark, Memory, Ramp, Scale, TAIL_DB, Unit, ring,
    samples,
};

use crate::{Coef, Out, Svf};

#[cfg(test)]
mod tests;

/// The cutoff glides on `log2(Hz)`, and the damping in a straight line, over this.
const GLIDE_S: f64 = 0.010;
/// The highest cutoff, a part of the rate: only a rate under 41 kHz comes to it.
const TOP: f64 = 0.49;

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "ON",
        long: "Filter in, or out and the sound left as it was",
        kind: Kind::Switch { positions: &["out", "in"], ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "pass",
        short: "PASS",
        long: "What gets through: low, the bottom, up to the cutoff, darker; band, only what's round the \
               cutoff, thin or nasal; high, the top, down to the cutoff, thinner; notch, all but the cutoff",
        kind: Kind::Switch { positions: &["low", "band", "high", "notch"], ratios: false },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "cutoff",
        short: "CUTOFF",
        long: "Where the filter turns, as a frequency (`800 Hz`)",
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
        id: "q",
        short: "Q",
        long: "How sharp it is at the cutoff: 0.7 is even, with no peak; more makes the cutoff ring out, and \
               louder, 20 dB up at 10; the notch gets narrower instead",
        kind: Kind::Value {
            lo: 0.5,
            hi: 50.0,
            scale: Scale::Log,
            fine: 1.0 / 12.0,
            coarse: 1.0,
            unit: Unit::Q,
        },
        default: std::f64::consts::FRAC_1_SQRT_2,
        detent: std::f64::consts::FRAC_1_SQRT_2,
    },
];

/// The filter's controls. Their ranges are starting figures.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// One of the filter's ways out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Way {
    #[default]
    Low,
    Band,
    High,
    Notch,
}

impl Way {
    pub const ALL: [Way; 4] = [Way::Low, Way::Band, Way::High, Way::Notch];

    /// Its part of a sample out.
    #[inline]
    pub fn of(self, out: &Out) -> f64 {
        match self {
            Way::Low => out.lp,
            Way::Band => out.bp,
            Way::High => out.hp,
            Way::Notch => out.notch,
        }
    }
}

/// The gain and the phase, in radians, of a filter standing still, at `hz`, over 0 and under half of `rate`.
pub fn response(coef: &Coef, way: Way, hz: f64, rate: f64) -> (f64, f64) {
    let w = libm::tan(PI * hz / rate) * coef.a1 / coef.a2;
    let (gain, phase) = match way {
        Way::Low => (1.0, 0.0),
        Way::Band => (w, 0.5 * PI),
        Way::High => (w * w, PI),
        Way::Notch if w > 1.0 => (w * w - 1.0, PI),
        Way::Notch => (1.0 - w * w, 0.0),
    };
    let (re, im) = (1.0 - w * w, coef.k * w);
    (gain / libm::hypot(re, im), phase - libm::atan2(im, re))
}

/// How many samples a filter standing still goes on for, to `db` under the loudest that went in, whichever
/// way out it's heard by. A Q over 1 holds that much more than went in, and two poles in one place fall
/// slower than one, which is what the 20 dB are for.
pub fn rings(coef: &Coef, db: f64) -> usize {
    ring(coef.pole(), db - 20.0 + 20.0 * libm::log10(coef.k.min(1.0)))
}

/// The filter's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub pass: Way,
    /// Hz.
    pub cutoff: f64,
    pub q: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, pass: Way::Low, cutoff: 0.0, q: 0.0 };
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
            "pass" => self.pass as usize as f64,
            "cutoff" => self.cutoff,
            "q" => self.q,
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
            "pass" => self.pass = Way::ALL[(v as usize).min(Way::ALL.len() - 1)],
            "cutoff" => self.cutoff = v,
            "q" => self.q = v,
            _ => return false,
        }
        true
    }

    /// What's heard: a way out, or none, and the sound as it came.
    fn path(&self) -> Option<Way> {
        self.on.then_some(self.pass)
    }
}

fn coef(hz: f64, k: f64, rate: f64) -> Coef {
    Coef::new(libm::tan(PI * hz.min(TOP * rate) / rate), k)
}

dsp_control::stage!(Filter, Settings, most);

/// The filter in a chain, one or two channels, each on its own.
#[derive(Clone, Debug)]
pub struct Filter {
    rate: f64,
    svf: [Svf; 2],
    coef: Coef,
    /// The cutoff in force, as `log2(Hz)`, and the damping, `1/q`.
    lf: Ramp,
    k: Ramp,
    path: Fade<Option<Way>>,
    sent: Settings,
    /// Nothing run yet: a setting is taken at once.
    fresh: bool,
}

impl Filter {
    /// The cutoff stops at a part of the rate ([`dsp_control::Stage::most`]).
    pub fn most(rate: f64, control: &str) -> Option<f64> {
        (control == "cutoff").then_some(TOP * rate)
    }

    /// A filter at `rate` Hz, at its defaults (in, low, 1 kHz).
    pub fn new(rate: f64) -> Filter {
        let s = Settings::default();
        let glide = samples(GLIDE_S, rate);
        Filter {
            rate,
            svf: [Svf::new(); 2],
            coef: coef(s.cutoff, 1.0 / s.q, rate),
            lf: Ramp::new(libm::log2(s.cutoff), glide),
            k: Ramp::new(1.0 / s.q, glide),
            path: Fade::new(s.path(), samples(FADE_S, rate)),
            sent: s,
            fresh: true,
        }
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`. One that
    /// has run nothing yet takes them at once. The cutoff and the Q glide over 10 ms; In and the way out
    /// crossfade over 10. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        let was = std::mem::replace(&mut self.sent, s);
        let (lf, k) = (libm::log2(s.cutoff), 1.0 / s.q);
        if self.fresh {
            self.lf.jump(lf);
            self.k.jump(k);
            self.path.jump(s.path());
            self.coef = coef(s.cutoff, k, self.rate);
            return;
        }
        if s.cutoff != was.cutoff {
            self.lf.retarget(lf);
        }
        if s.q != was.q {
            self.k.retarget(k);
        }
        self.path.set(s.path());
    }

    /// The settings last sent, held: in force once [`Filter::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lf.done() && self.k.done() && self.path.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        let coef = coef(s.cutoff, 1.0 / s.q, self.rate);
        Facts {
            tail: rings(&coef, TAIL_DB),
            memory: Memory::Short(rings(&coef, MEMORY_DB)),
            mark: Mark::of(self.rate, |hz| response(&coef, s.pass, hz, self.rate)),
            aliasing: Aliasing::None,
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
        if !self.lf.done() || !self.k.done() {
            let (lf, k) = (self.lf.advance(), self.k.advance());
            // Landed, the frequency sent exactly, not `exp2` of its log.
            let hz = if self.lf.done() { self.sent.cutoff } else { libm::exp2(lf) };
            self.coef = coef(hz, k, self.rate);
        }
        let (from, to, t) = self.path.advance();
        let mut y = x;
        for c in 0..C {
            let out = self.svf[c].run(&self.coef, x[c]);
            let pick = |way: Option<Way>| way.map_or(x[c], |w| w.of(&out));
            y[c] = if t == 1.0 { pick(to) } else { (1.0 - t) * pick(from) + t * pick(to) };
        }
        y
    }
}
