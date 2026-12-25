//! The tilt as a chain's [`Stage`](dsp_control::Stage) (2026-12-24, for futz: step 3 of the family's
//! `SURVEY-effects-2026-12-17.md`): its slope, through 1 kHz or only above it, as controls.
//!
//! It's [`crate::Tilt`]'s own arithmetic, kept in `f64` from end to end, where [`crate::Tilt::run`] rounds
//! each sample to `f32`; and its slope glides a sample at a time, where that one's moves every 32, which a tone
//! under a held key shows. The two tilts, through and above, are both run always, so going from one to the
//! other finds it where the sound is.

use std::f64::consts::TAU;

use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Kind, MEMORY_DB, Mark, Memory, Ramp, Scale, TAIL_DB, Unit, ring,
    samples,
};

use crate::{MAX_TILT, PIVOT_HZ, Tilt as Part};

#[cfg(test)]
mod tests;

/// The slope glides in a straight line over this.
const GLIDE_S: f64 = 0.010;

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "IN",
        long: "The tilt in, or out and the sound left as it was",
        kind: Kind::Switch { positions: &["out", "in"], ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "slope",
        short: "SLOPE",
        long: "How much brighter or, under 0 dB, duller, in dB for each octave away from 1 kHz: -1.5 dB is a \
               sound a little way off, -6 dB is muffled",
        kind: Kind::Value {
            lo: -MAX_TILT,
            hi: MAX_TILT,
            scale: Scale::Linear,
            fine: 0.25,
            coarse: 1.0,
            unit: Unit::Db,
        },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "part",
        short: "PART",
        long: "What's tilted: all of it, the bottom going up as the top comes down; or only above 1 kHz, the \
               bottom left as it is, as distance dulls a sound",
        kind: Kind::Switch { positions: &["all", "above"], ratios: false },
        default: 0.0,
        detent: 0.0,
    },
];

/// The tilt's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// Which side of 1 kHz is tilted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    /// Both: the slope goes through 1 kHz.
    #[default]
    All,
    /// Only over it.
    Above,
}

/// The tilt's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// dB an octave.
    pub slope: f64,
    pub part: Side,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { on: true, slope: 0.0, part: Side::All }
    }
}

impl Settings {
    /// The value of a control, by its id.
    pub fn get(&self, id: &str) -> Option<f64> {
        match id {
            "in" => Some(f64::from(u8::from(self.on))),
            "slope" => Some(self.slope),
            "part" => Some(self.part as usize as f64),
            _ => None,
        }
    }

    /// Sets a control by its id, held to its range. False if there's none such.
    pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
        let Some(v) = dsp_control::find(CONTROLS, id).map(|c| c.clamp(v)) else { return false };
        match id {
            "in" => self.on = v >= 0.5,
            "slope" => self.slope = v,
            _ => self.part = if v >= 0.5 { Side::Above } else { Side::All },
        }
        true
    }

    /// Every control held to its range.
    pub fn held(&self) -> Settings {
        Settings { slope: CONTROLS[1].clamp(self.slope), ..*self }
    }

    fn path(&self) -> Option<Side> {
        self.on.then_some(self.part)
    }
}

dsp_control::stage!(Tilt, Settings);

/// The tilt in a chain, one or two channels.
#[derive(Clone)]
pub struct Tilt {
    rate: f64,
    /// Through 1 kHz, and above it, as [`Side`] has them.
    parts: [Part; 2],
    slope: Ramp,
    path: Fade<Option<Side>>,
    sent: Settings,
    /// Nothing run yet: a setting is taken at once.
    fresh: bool,
}

fn parts(slope: f64, rate: f64) -> [Part; 2] {
    let pivot = PIVOT_HZ / rate;
    [Part::new(slope, pivot), Part::above(slope, pivot)]
}

impl Tilt {
    /// A tilt at `rate` Hz, at its defaults (in, flat, through 1 kHz).
    pub fn new(rate: f64) -> Tilt {
        let s = Settings::default();
        Tilt {
            rate,
            parts: parts(s.slope, rate),
            slope: Ramp::new(s.slope, samples(GLIDE_S, rate)),
            path: Fade::new(s.path(), samples(FADE_S, rate)),
            sent: s,
            fresh: true,
        }
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`. One that
    /// has run nothing yet takes them at once. The slope glides, and In and which part crossfade, over
    /// 10 ms. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        if self.fresh {
            self.parts = parts(s.slope, self.rate);
            self.slope.jump(s.slope);
            self.path.jump(s.path());
            return;
        }
        if s.slope != self.slope.target() {
            self.slope.retarget(s.slope);
        }
        self.path.set(s.path());
    }

    /// The settings last sent, held: in force once [`Tilt::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.slope.done() && self.path.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        let part = &parts(s.slope, self.rate)[s.part as usize];
        // One shelf after another: no longer than each in turn. 20 dB more for each, since two poles in one
        // place fall slower than one.
        let rings = |db: f64| part.shelves.iter().map(|sh| ring(sh.a1, db - 20.0)).sum::<usize>();
        Facts {
            tail: rings(TAIL_DB),
            memory: Memory::Short(rings(MEMORY_DB)),
            mark: Mark::of(self.rate, |hz| response(part, hz / self.rate)),
            aliasing: Aliasing::None,
            ..Facts::THROUGH
        }
    }

    /// One channel, in place.
    pub fn process(&mut self, x: &mut [f64]) {
        for v in x {
            *v = self.tick([*v, *v])[0];
        }
    }

    /// Two channels, in place.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (a, b) in l.iter_mut().zip(r) {
            [*a, *b] = self.tick([*a, *b]);
        }
    }

    #[inline]
    fn tick(&mut self, x: [f64; 2]) -> [f64; 2] {
        self.fresh = false;
        if !self.slope.done() {
            let slope = self.slope.advance();
            self.parts.iter_mut().for_each(|p| p.at(slope));
        }
        let out = [self.parts[0].tick(x), self.parts[1].tick(x)];
        let pick = |side: Option<Side>| side.map_or(x, |s| out[s as usize]);
        let (from, to, t) = self.path.advance();
        if t == 1.0 {
            return pick(to);
        }
        let (a, b) = (pick(from), pick(to));
        [0, 1].map(|c| (1.0 - t) * a[c] + t * b[c])
    }
}

/// A tilt standing still, at `f` cycles a sample: its gain, and its phase in radians.
fn response(part: &Part, f: f64) -> (f64, f64) {
    let (sin, cos) = libm::sincos(TAU * f);
    let (mut gain, mut phase) = (part.gain, 0.0);
    for s in &part.shelves {
        let (num, den) = ((s.b0 + s.b1 * cos, -s.b1 * sin), (1.0 + s.a1 * cos, -s.a1 * sin));
        gain *= libm::hypot(num.0, num.1) / libm::hypot(den.0, den.1);
        phase += libm::atan2(num.1, num.0) - libm::atan2(den.1, den.0);
    }
    (gain, phase)
}
