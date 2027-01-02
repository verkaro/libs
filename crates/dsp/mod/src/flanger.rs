//! The flanger: the sound with itself a moment late, the moment swept, and what comes of the line fed back
//! into it.
//!
//! At a delay of `τ` seconds the two cancel at `(2k + 1) / 2τ` and add at `k / τ`, a comb whose teeth close up as
//! the delay grows. Half and half cancels all the way with no feedback. Feedback `g` sharpens the peaks, to
//! `½ + ½/(1 − g)` at half and half: 3.5 dB at 50 %, and 20 at 95. Below 0 it sharpens between them.
//!
//! - **Not late:** the sound as it came in is there at once.
//! - **It doesn't go through zero** (the brief's choice 8): the delay stops two samples short of the sound, one for
//!   the read and one for what's fed back, which can't come round sooner.
//! - **Feedback is under 1,** so it always dies away, however slowly.

use dsp_control::lfo::{Lfo, Shape};
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, MEMORY_DB, Mark, Memory, Peaks, RAMP_S, Ramp, Scale, Shows,
    TAIL_DB, Unit, fade, retarget, ring, row, samples, settle,
};
use dsp_delay::Delay;

use crate::blend::{Blend, Share};
use crate::{DELAY_SECS, FLANGER_START, start};

#[cfg(test)]
mod tests;

const MAX_DELAY_SECS: f64 = 0.010;
/// The shortest delay, samples.
const LEAST: f64 = 2.0;

const CONTROLS: &[Control] = &[
    row::switch("in", "ON", "The flanger in, or out and the sound left as it was", &["out", "in"], 1.0),
    row::value(
        ["rate", "RATE", "How often it sweeps up and down: 0.2 Hz is a slow jet, over 2 a warble"],
        (0.02, 5.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::itself(Shows::Rate),
        0.2,
    ),
    row::value(
        [
            "delay",
            "DELAY",
            "How far behind the copy is, about: under 1 ms sweeps the top like a jet, 5 and over sounds like a pipe",
        ],
        (0.000_1, MAX_DELAY_SECS),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::itself(Shows::Seconds),
        0.001,
    ),
    row::value(
        [
            "sweep",
            "SWEEP",
            "How far the delay goes either way, of itself: 0 % holds it still, 100 % takes it nearly to nothing",
        ],
        (0.0, 100.0),
        Scale::Linear,
        (1.0, 10.0),
        Unit::itself(Shows::Percent),
        80.0,
    ),
    row::value(
        [
            "feedback",
            "FEEDBACK",
            "How much goes round again: more rings, as a pipe does, and is louder at its peaks; under 0 it's hollower, \
             with less at the bottom",
        ],
        (-95.0, 95.0),
        Scale::Linear,
        (1.0, 5.0),
        Unit::itself(Shows::Percent),
        50.0,
    ),
    row::mix(
        "How much of what's heard is the copy: at 50 % the sweep cuts deepest, 100 % is the copy alone, and 0 % the \
         sound as it came in",
        50.0,
    ),
];

/// The flanger's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The flanger's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Hz.
    pub rate: f64,
    /// Seconds.
    pub delay: f64,
    /// Per cent of the delay, either way.
    pub sweep: f64,
    /// Per cent, −95 to 95.
    pub feedback: f64,
    /// Per cent the copy, 0 to 100, equal in gain.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, rate: 0.0, delay: 0.0, sweep: 0.0, feedback: 0.0, mix: 0.0 };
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
            "delay" => self.delay,
            "sweep" => self.sweep,
            "feedback" => self.feedback,
            "mix" => self.mix,
            _ => return None,
        })
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "rate" => self.rate = v,
            "delay" => self.delay = v,
            "sweep" => self.sweep = v,
            "feedback" => self.feedback = v,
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
    /// Where in its cycle the sweep was at the block's last sample, 0 to 1.
    pub phase: f64,
    /// The delay there, ms.
    pub delay_ms: f64,
}

dsp_control::stage!(Flanger, Settings, start_at);

/// The flanger, one channel or two swept together.
pub struct Flanger {
    rate: f64,
    lines: [Delay; 2],
    lfo: Lfo,
    /// Seconds.
    delay: Ramp,
    /// Of the delay, 0 to 1.
    sweep: Ramp,
    /// −0.95 to 0.95.
    feedback: Ramp,
    blend: Blend,
    on: Fade<bool>,
    sent: Settings,
    /// The LFO's place and the delay, samples, at the last sample.
    place: f64,
    at: f64,
    readouts: Readouts,
    fresh: bool,
}

/// How far a delay of `delay` samples goes either way, samples: no further than leaves it [`LEAST`].
#[inline]
fn reach(delay: f64, sweep: f64) -> f64 {
    (delay * sweep).min(delay - LEAST)
}

impl Flanger {
    /// A flanger at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Flanger {
        let s = Settings::default();
        let slow = samples(DELAY_SECS, rate);
        let longest = libm::ceil(2.0 * MAX_DELAY_SECS * rate) as usize + 1;
        Flanger {
            rate,
            lines: std::array::from_fn(|_| Delay::new(longest)),
            lfo: Lfo::new(s.rate, start(0, FLANGER_START), rate),
            delay: Ramp::new(s.delay, slow),
            sweep: Ramp::new(s.sweep / 100.0, slow),
            feedback: Ramp::new(s.feedback / 100.0, samples(RAMP_S, rate)),
            blend: Blend::new(Share::Gain, s.mix, rate),
            on: Fade::new(s.on, samples(FADE_S, rate)),
            sent: s,
            place: 0.0,
            at: 0.0,
            readouts: Readouts {
                in_peak_db: -300.0,
                out_peak_db: -300.0,
                gr_db: 0.0,
                phase: 0.0,
                delay_ms: 0.0,
            },
            fresh: true,
        }
    }

    /// What says where the sweep starts: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.lfo.start(start(seed, FLANGER_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is swept as
    /// the whole is, if the rate was steady before. Before anything is run, and started early by what
    /// [`Flanger::facts`] says it remembers.
    pub fn start_at(&mut self, n: u64) {
        self.lfo.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The rate glides over 10 ms, the delay and the
    /// sweep move over half a second, the feedback and the mix ramp over 5 ms, and in and out crossfade over
    /// 10 ms. Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        if self.fresh {
            self.lfo.jump(s.rate);
            self.delay.jump(s.delay);
            self.sweep.jump(s.sweep / 100.0);
            self.feedback.jump(s.feedback / 100.0);
            self.blend.jump(s.mix);
            self.on.jump(s.on);
            return;
        }
        self.lfo.retarget(s.rate);
        retarget(&mut self.delay, s.delay);
        retarget(&mut self.sweep, s.sweep / 100.0);
        retarget(&mut self.feedback, s.feedback / 100.0);
        self.blend.set(s.mix);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Flanger::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lfo.done()
            && self.delay.done()
            && self.sweep.done()
            && self.feedback.done()
            && self.blend.done()
            && self.on.done()
    }

    /// What a chain has to know of it, as last set. With a lot of feedback it remembers for seconds.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        let delay = s.delay * self.rate;
        // The furthest back the line is read, and the two samples past it that a read takes.
        let back = libm::ceil(delay + reach(delay, s.sweep / 100.0)) as usize + 2;
        let g = (s.feedback / 100.0).abs();
        // Once through, and as many times round as it takes from the loudest it can build up to, `1 / (1 − g)`.
        let round = |db: f64| back * (1 + ring(g, db + 20.0 * libm::log10(1.0 - g)));
        Facts {
            tail: round(TAIL_DB),
            memory: Memory::Short(round(MEMORY_DB)),
            mark: Mark::Off,
            // What a moving read leaves of the images either side of it.
            aliasing: Aliasing::Fault,
            ..Facts::THROUGH
        }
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
        let delay_ms = 1000.0 * self.at / self.rate;
        self.readouts = Readouts { in_peak_db, out_peak_db, gr_db: 0.0, phase: self.place, delay_ms };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], peaks: &mut Peaks) -> [f64; C] {
        self.fresh = false;
        let at = self.lfo.advance();
        let delay = self.delay.advance() * self.rate;
        let delay = delay + reach(delay, self.sweep.advance()) * at.wave(Shape::Sine);
        (self.place, self.at) = (at.place, delay);
        let feedback = self.feedback.advance();
        let gains = self.blend.advance();
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            // Read before this sample's written, so a sample nearer.
            let copy = self.lines[c].read(delay - 1.0);
            self.lines[c].write(settle(x[c] + feedback * copy));
            let flanged = gains.of(x[c], copy);
            let pick = |on: bool| if on { flanged } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
