//! The tremolo: the level going up and down, from as it was to a depth under it.
//!
//! The gain is `1 − D·(1 − w) / 2` for a wave `w` from −1 to 1, so it's never over 1. With a lead, the right
//! side's wave is ahead of the left's: at 180 degrees one is up when the other's down.
//!
//! Each sample is worked out alone, from its number.

use dsp_control::lfo::{At, Lfo, Shape};
use dsp_control::{
    Aliasing, Channels, Control, FADE_S, Facts, Fade, Mark, Memory, Peaks, RAMP_S, Ramp, Scale, Shows, Unit,
    fade, retarget, row, samples,
};

use crate::{TREMOLO_START, start};

#[cfg(test)]
mod tests;

const SHAPES: [Shape; 3] = [Shape::Sine, Shape::Triangle, Shape::Square];

const CONTROLS: &[Control] = &[
    row::switch("in", "ON", "The tremolo in, or out and the sound left as it was", &["out", "in"], 1.0),
    row::value(
        [
            "rate",
            "RATE",
            "How often the level goes up and down: 1 Hz is a swell, 5 an old amplifier's, 20 a flutter",
        ],
        (0.5, 20.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::itself(Shows::Rate),
        5.0,
    ),
    row::value(
        ["depth", "DEPTH", "How far down it goes: 50 % is half as loud at the bottom, 100 % is silent there"],
        (0.0, 100.0),
        Scale::Linear,
        (1.0, 10.0),
        Unit::itself(Shows::Percent),
        50.0,
    ),
    row::switch(
        "shape",
        "SHAPE",
        "How it goes: sine smoothly, triangle in straight lines, square on and off, as a chopper",
        &["sine", "triangle", "square"],
        0.0,
    ),
    row::value(
        [
            "lead",
            "LEAD",
            "How far the right side is ahead of the left: at 0 they move together, at 180 the sound goes from side to \
             side",
        ],
        (0.0, 180.0),
        Scale::Linear,
        (5.0, 45.0),
        Unit::itself(Shows::Degrees),
        0.0,
    ),
];

/// The tremolo's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The tremolo's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Hz.
    pub rate: f64,
    /// Per cent, 0 to 100.
    pub depth: f64,
    pub shape: Shape,
    /// Degrees, 0 to 180.
    pub lead: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, rate: 0.0, depth: 0.0, shape: Shape::Sine, lead: 0.0 };
        for c in CONTROLS {
            s.put(c.id, c.default);
        }
        s
    }
}

dsp_control::by_id!(Settings, CONTROLS);

impl Settings {
    /// The value of a control, by its id.
    pub fn get(&self, id: &str) -> Option<f64> {
        Some(match id {
            "in" => f64::from(u8::from(self.on)),
            "rate" => self.rate,
            "depth" => self.depth,
            "shape" => SHAPES.iter().position(|s| *s == self.shape)? as f64,
            "lead" => self.lead,
            _ => return None,
        })
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "rate" => self.rate = v,
            "depth" => self.depth = v,
            "shape" => self.shape = SHAPES[(v as usize).min(SHAPES.len() - 1)],
            "lead" => self.lead = v,
            _ => return false,
        }
        true
    }

    fn wave(&self) -> Wave {
        Wave { shape: self.shape, lead: self.lead / 360.0 }
    }
}

/// What a crossfade goes between.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Wave {
    shape: Shape,
    /// How far ahead the right is, of a cycle.
    lead: f64,
}

impl Wave {
    /// Side `c`'s wave. With no lead the right's is the left's to the bit.
    #[inline]
    fn at(self, at: At, c: usize) -> f64 {
        if c == 0 || self.lead == 0.0 { at } else { at.ahead(self.lead) }.wave(self.shape)
    }
}

/// What the last block read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readouts {
    pub in_peak_db: f64,
    pub out_peak_db: f64,
    /// Always 0: nothing here follows a level.
    pub gr_db: f64,
    /// Where in its cycle the left's wave was at the block's last sample, 0 to 1.
    pub phase: f64,
}

dsp_control::stage!(Tremolo, Settings, start_at);

/// The tremolo, one channel or two.
pub struct Tremolo {
    lfo: Lfo,
    /// 0 to 1.
    depth: Ramp,
    wave: Fade<Wave>,
    on: Fade<bool>,
    sent: Settings,
    /// The LFO's place at the last sample.
    place: f64,
    readouts: Readouts,
    fresh: bool,
}

impl Tremolo {
    /// A tremolo at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Tremolo {
        let s = Settings::default();
        let over = samples(FADE_S, rate);
        Tremolo {
            lfo: Lfo::new(s.rate, start(0, TREMOLO_START), rate),
            depth: Ramp::new(s.depth / 100.0, samples(RAMP_S, rate)),
            wave: Fade::new(s.wave(), over),
            on: Fade::new(s.on, over),
            sent: s,
            place: 0.0,
            readouts: Readouts { in_peak_db: -300.0, out_peak_db: -300.0, gr_db: 0.0, phase: 0.0 },
            fresh: true,
        }
    }

    /// What says where the wave starts: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.lfo.start(start(seed, TREMOLO_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is the whole's
    /// to the bit, if the rate was steady before. Before anything is run.
    pub fn start_at(&mut self, n: u64) {
        self.lfo.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The rate glides over 10 ms, the depth ramps
    /// over 5 ms, and the rest crossfade over 10 ms. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        if self.fresh {
            self.lfo.jump(s.rate);
            self.depth.jump(s.depth / 100.0);
            self.wave.jump(s.wave());
            self.on.jump(s.on);
            return;
        }
        self.lfo.retarget(s.rate);
        retarget(&mut self.depth, s.depth / 100.0);
        self.wave.set(s.wave());
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Tremolo::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lfo.done() && self.depth.done() && self.wave.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set. With a lead it's two channels', since the sides differ.
    pub fn facts(&self) -> Facts {
        if !self.sent.on {
            return Facts::THROUGH;
        }
        Facts {
            channels: if self.sent.lead == 0.0 { Channels::Either } else { Channels::Two },
            memory: Memory::None,
            mark: Mark::Off,
            // The lines it puts either side of a tone.
            aliasing: Aliasing::Effect,
            ..Facts::THROUGH
        }
    }

    pub fn readouts(&self) -> Readouts {
        self.readouts
    }

    /// One channel, in place: the left, if there's a lead.
    pub fn process(&mut self, x: &mut [f64]) {
        let mut peaks = Peaks::default();
        for v in x.iter_mut() {
            [*v] = self.tick([*v], &mut peaks);
        }
        self.read(peaks);
    }

    /// Two channels, in place.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        let mut peaks = Peaks::default();
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            [*a, *b] = self.tick([*a, *b], &mut peaks);
        }
        self.read(peaks);
    }

    fn read(&mut self, peaks: Peaks) {
        let (in_peak_db, out_peak_db) = peaks.db();
        self.readouts = Readouts { in_peak_db, out_peak_db, gr_db: 0.0, phase: self.place };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], peaks: &mut Peaks) -> [f64; C] {
        self.fresh = false;
        let at = self.lfo.advance();
        self.place = at.place;
        let depth = self.depth.advance();
        let (wave_from, wave_to, wave_t) = self.wave.advance();
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            let new = wave_to.at(at, c);
            let wave = if wave_t == 1.0 { new } else { fade(wave_from.at(at, c), new, wave_t) };
            let moved = x[c] * (1.0 - depth * (0.5 * (1.0 - wave)));
            let pick = |on: bool| if on { moved } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
