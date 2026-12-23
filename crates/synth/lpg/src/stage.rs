//! The low-pass gate as a chain's [`Stage`](dsp_control::Stage) (2026-12-23, step S10 of the family's
//! `BRIEF-lunchbox-libs.md`, for futz): its light from its settings, held where it's put.
//!
//! What it gives is [`Lpg::run`]'s, to the bit, with the cell already where the light has it. **A light that's
//! moved is followed as a cell follows it,** up in 5 ms and down in its times off, so a setting changed as
//! it runs is a strike or a fade and never a step. The light doesn't move by itself: there's no LFO in libs yet
//! (Modulation's M1). Its facts are the held light's.

use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Kind, MEMORY_DB, Mark, Memory, RAMP_S, Ramp, Scale, TAIL_DB,
    Unit, samples,
};
use dsp_svf::stage::{Way, response, rings};

use crate::{CONTROLS as PART, Lpg, Mode, cutoff};

#[cfg(test)]
mod tests;

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "ON",
        long: "Gate in, or out and the sound left as it was",
        kind: Kind::Switch { positions: &["out", "in"], ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "light",
        short: "LIGHT",
        long: "How far open it's held: 1 is all the way, 0 is silence, and in between it's darker, quieter or \
               both, by the mode. Turned down as it runs, it fades as a struck thing does",
        kind: Kind::Value {
            lo: 0.0,
            hi: 1.0,
            scale: Scale::Linear,
            fine: 0.01,
            coarse: 0.1,
            unit: Unit::Plain,
        },
        default: 1.0,
        detent: 1.0,
    },
    PART[0],
    PART[1],
    PART[2],
    PART[3],
];

/// The gate's controls: In, the light, and the part's own ([`crate::controls`]).
pub fn controls() -> &'static [Control] {
    CONTROLS
}

const MODES: [Mode; 3] = [Mode::LowPass, Mode::Vca, Mode::Both];

/// The gate's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// 0 to 1.
    pub light: f64,
    pub mode: Mode,
    /// The cell's two times off, in octaves of a second, as [`crate::Vactrol::short`] and `long` have them.
    pub short: f64,
    pub long: f64,
    /// The power of the level that the gain is.
    pub response: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, light: 0.0, mode: Mode::Both, short: 0.0, long: 0.0, response: 0.0 };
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
            "light" => self.light,
            "mode" => self.mode as usize as f64,
            "off.short" => self.short,
            "off.long" => self.long,
            "response" => self.response,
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
            "light" => self.light = v,
            "mode" => self.mode = MODES[(v as usize).min(MODES.len() - 1)],
            "off.short" => self.short = v,
            "off.long" => self.long = v,
            "response" => self.response = v,
            _ => return false,
        }
        true
    }

    /// What's heard: a mode, or none, and the sound as it came.
    fn path(&self) -> Option<Mode> {
        self.on.then_some(self.mode)
    }
}

dsp_control::stage!(Gate, Settings);

/// The low-pass gate in a chain, one or two channels, each with a cell of its own under one light.
#[derive(Clone, Debug)]
pub struct Gate {
    rate: f64,
    gates: [Lpg; 2],
    response: Ramp,
    path: Fade<Option<Mode>>,
    sent: Settings,
    /// Nothing run yet: a setting is taken at once.
    fresh: bool,
}

impl Gate {
    /// A gate at `rate` Hz, at its defaults (in, both, full open).
    pub fn new(rate: f64) -> Gate {
        let s = Settings::default();
        let mut g = Gate {
            rate,
            gates: [Lpg::new(rate); 2],
            response: Ramp::new(s.response, samples(RAMP_S, rate)),
            path: Fade::new(s.path(), samples(FADE_S, rate)),
            sent: s,
            fresh: true,
        };
        g.set(&s);
        g
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`. One that
    /// has run nothing yet takes them at once, its cell too. After that the light's cell follows it; the
    /// response ramps over 5 ms, and the mode and In crossfade over 10. Allocates nothing; may run on the
    /// audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        for g in &mut self.gates {
            (g.cell.short, g.cell.long) = (s.short, s.long);
            if self.fresh {
                g.cell.jump(s.light);
            }
        }
        if self.fresh {
            self.response.jump(s.response);
            self.path.jump(s.path());
            return;
        }
        if s.response != self.response.target() {
            self.response.retarget(s.response);
        }
        self.path.set(s.path());
    }

    /// The settings last sent, held: in force once [`Gate::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether the cell has come to its light, and every ramp and crossfade has ended.
    pub fn settled(&self) -> bool {
        self.gates[0].cell.level() == self.sent.light && self.response.done() && self.path.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        if s.light == 0.0 {
            return Facts { mark: Mark::Off, ..Facts::THROUGH };
        }
        if s.mode == Mode::Vca {
            return Facts::THROUGH;
        }
        // With the light held it's a filter standing still.
        let coef = cutoff(s.light, self.rate);
        Facts {
            tail: rings(&coef, TAIL_DB),
            memory: Memory::Short(rings(&coef, MEMORY_DB)),
            mark: Mark::of(self.rate, |hz| response(&coef, Way::Low, hz, self.rate)),
            aliasing: Aliasing::None,
            ..Facts::THROUGH
        }
    }

    /// One channel, in place.
    pub fn process(&mut self, x: &mut [f64]) {
        for v in x {
            [*v] = self.tick([*v]);
        }
        // The other cell sees the same light, whether or not it's heard.
        self.gates[1].cell = self.gates[0].cell;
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
        let response = self.response.advance();
        let (from, to, t) = self.path.advance();
        let mut y = x;
        for c in 0..C {
            self.gates[c].response = response;
            let ways = self.gates[c].ways(x[c], self.sent.light);
            let pick = |mode: Option<Mode>| mode.map_or(x[c], |m| ways.by(m));
            y[c] = if t == 1.0 { pick(to) } else { (1.0 - t) * pick(from) + t * pick(to) };
        }
        y
    }
}
