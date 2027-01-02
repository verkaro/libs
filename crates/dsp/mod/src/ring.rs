//! The ring modulator: the sound times a sine, the carrier. Every frequency `f` in it becomes two, `f` less the
//! carrier and `f` more, each half as loud, and `f` itself is gone, but for what the mix brings back.
//!
//! What passes half the rate folds back, as it does anywhere two sounds are multiplied: it's worked at the
//! rate (the brief's choice 6), and a voice under a carrier of 2 kHz hardly reaches it.
//!
//! Each sample is worked out alone, from its number.

use dsp_control::lfo::{Lfo, Shape};
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Mark, Memory, Peaks, Scale, Unit, fade, row, samples,
};

use crate::blend::{Blend, Share};
use crate::{RING_START, start};

#[cfg(test)]
mod tests;

const CONTROLS: &[Control] = &[
    row::switch(
        "in",
        "ON",
        "The ring modulator in, or out and the sound left as it was",
        &["out", "in"],
        1.0,
    ),
    row::value(
        [
            "carrier",
            "CARRIER",
            "The tone the sound is multiplied by: under 20 Hz it flutters, near 30 it's a robot's growl, and in the \
             hundreds a voice turns to bells and radio",
        ],
        (1.0, 2_000.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::Hz,
        30.0,
    ),
    row::mix(
        "How much of what's heard is the ringing: 100 % is all of it, with the sound's own pitch gone, and less \
         brings the words back",
        100.0,
    ),
];

/// The ring modulator's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The ring modulator's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Hz.
    pub carrier: f64,
    /// Per cent ringing, 0 to 100, equal in power.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, carrier: 0.0, mix: 0.0 };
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
            "carrier" => self.carrier,
            "mix" => self.mix,
            _ => return None,
        })
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "carrier" => self.carrier = v,
            "mix" => self.mix = v,
            _ => return false,
        }
        true
    }
}

/// What the last block read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readouts {
    pub in_peak_db: f64,
    pub out_peak_db: f64,
    /// Always 0: nothing here follows a level.
    pub gr_db: f64,
    /// Where in its cycle the carrier was at the block's last sample, 0 to 1.
    pub phase: f64,
}

dsp_control::stage!(Ring, Settings, start_at);

/// The ring modulator, one channel or two on one carrier.
pub struct Ring {
    carrier: Lfo,
    blend: Blend,
    on: Fade<bool>,
    sent: Settings,
    /// The carrier's place at the last sample.
    place: f64,
    readouts: Readouts,
    fresh: bool,
}

impl Ring {
    /// A ring modulator at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Ring {
        let s = Settings::default();
        Ring {
            carrier: Lfo::new(s.carrier, start(0, RING_START), rate),
            blend: Blend::new(Share::Power, s.mix, rate),
            on: Fade::new(s.on, samples(FADE_S, rate)),
            sent: s,
            place: 0.0,
            readouts: Readouts { in_peak_db: -300.0, out_peak_db: -300.0, gr_db: 0.0, phase: 0.0 },
            fresh: true,
        }
    }

    /// What says where the carrier starts: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.carrier.start(start(seed, RING_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is the whole's
    /// to the bit, if the carrier was steady before. Before anything is run.
    pub fn start_at(&mut self, n: u64) {
        self.carrier.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The carrier glides over 10 ms, the mix ramps
    /// over 5 ms, and in and out crossfade over 10 ms. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        if self.fresh {
            self.carrier.jump(s.carrier);
            self.blend.jump(s.mix);
            self.on.jump(s.on);
            return;
        }
        self.carrier.retarget(s.carrier);
        self.blend.set(s.mix);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Ring::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.carrier.done() && self.blend.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        if !self.sent.on {
            return Facts::THROUGH;
        }
        Facts { memory: Memory::None, mark: Mark::Off, aliasing: Aliasing::Effect, ..Facts::THROUGH }
    }

    pub fn readouts(&self) -> Readouts {
        self.readouts
    }

    /// One channel, in place.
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
        let at = self.carrier.advance();
        self.place = at.place;
        let carrier = at.wave(Shape::Sine);
        let gains = self.blend.advance();
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            let rung = gains.of(x[c], x[c] * carrier);
            let pick = |on: bool| if on { rung } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
