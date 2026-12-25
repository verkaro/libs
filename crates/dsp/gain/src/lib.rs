//! A gain, as a chain's [`Stage`](dsp_control::Stage) (written here 2026-12-24, for futz: step 3 of the
//! family's `SURVEY-effects-2026-12-17.md`): a sound turned up or down by so many dB.
//!
//! The arithmetic is one multiply. What's here is what every unit has round it: its control as data, its
//! settings by value, a ramp when it's moved so nothing clicks, and its [`Facts`]. Nothing is clipped, so a
//! sound may go over full scale and come back down in a later stage.

use dsp_control::{Control, FADE_S, Facts, Fade, Kind, RAMP_S, Ramp, Scale, Unit, samples};

#[cfg(test)]
mod tests;

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "IN",
        long: "The gain in, or out and the sound left as it was",
        kind: Kind::Switch { positions: &["out", "in"], ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "gain",
        short: "GAIN",
        long: "How much louder, or, under 0 dB, quieter: 6 dB up is twice the size, 10 dB sounds about twice as \
               loud. Nothing is clipped",
        kind: Kind::Value {
            lo: -60.0,
            hi: 40.0,
            scale: Scale::Linear,
            fine: 0.5,
            coarse: 3.0,
            unit: Unit::Db,
        },
        default: 0.0,
        detent: 0.0,
    },
];

/// The gain's controls. Their ranges are starting figures.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The gain's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// dB.
    pub gain: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { on: true, gain: 0.0 }
    }
}

impl Settings {
    /// The value of a control, by its id.
    pub fn get(&self, id: &str) -> Option<f64> {
        match id {
            "in" => Some(f64::from(u8::from(self.on))),
            "gain" => Some(self.gain),
            _ => None,
        }
    }

    /// Sets a control by its id, held to its range. False if there's none such.
    pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
        let Some(c) = dsp_control::find(CONTROLS, id) else { return false };
        match id {
            "in" => self.on = c.clamp(v) >= 0.5,
            _ => self.gain = c.clamp(v),
        }
        true
    }

    /// Every control held to its range.
    pub fn held(&self) -> Settings {
        Settings { on: self.on, gain: CONTROLS[1].clamp(self.gain) }
    }
}

dsp_control::stage!(Gain, Settings);

/// The gain in a chain, one or two channels.
#[derive(Clone, Debug)]
pub struct Gain {
    /// In amplitude: exactly 1 at 0 dB.
    times: Ramp,
    on: Fade<bool>,
    sent: Settings,
    /// Nothing run yet: a setting is taken at once.
    fresh: bool,
}

impl Gain {
    /// A gain at `rate` Hz, at its defaults (in, 0 dB).
    pub fn new(rate: f64) -> Gain {
        Gain {
            times: Ramp::new(1.0, samples(RAMP_S, rate)),
            on: Fade::new(true, samples(FADE_S, rate)),
            sent: Settings::default(),
            fresh: true,
        }
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`. The
    /// gain ramps over 5 ms, and In crossfades over 10. One that has run nothing yet takes them at once.
    /// Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        self.sent = s.held();
        let times = core_units::db_to_gain(self.sent.gain);
        if self.fresh {
            self.times.jump(times);
            self.on.jump(self.sent.on);
            return;
        }
        if times != self.times.target() {
            self.times.retarget(times);
        }
        self.on.set(self.sent.on);
    }

    /// The settings last sent, held: in force once [`Gain::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether the ramp and the crossfade have ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.times.done() && self.on.done()
    }

    /// What a chain has to know of it: nothing, whatever it's set to.
    pub fn facts(&self) -> Facts {
        Facts::THROUGH
    }

    /// One channel, in place.
    pub fn process(&mut self, x: &mut [f64]) {
        for v in x {
            *v *= self.next();
        }
    }

    /// Two channels, in place.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        for (a, b) in l.iter_mut().zip(r) {
            let times = self.next();
            *a *= times;
            *b *= times;
        }
    }
    /// What the next sample is multiplied by: exactly 1 when it's out.
    #[inline]
    fn next(&mut self) -> f64 {
        self.fresh = false;
        let times = self.times.advance();
        let (from, to, t) = self.on.advance();
        let pick = |on: bool| if on { times } else { 1.0 };
        if t == 1.0 { pick(to) } else { (1.0 - t) * pick(from) + t * pick(to) }
    }
}
