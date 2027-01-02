//! The vibrato: the pitch going up and down, by a delay swept by a wave and heard alone.
//!
//! A delay moving at `d` seconds a second shifts a pitch by the ratio `1 − d`. So a depth in cents and a rate
//! say how far the delay sweeps: `r / 2πf` seconds either way for a sine and `r / 4f` for a triangle, `r` being
//! the depth as a ratio, `2^(cents / 1200) − 1`. The way up is the depth; the way down is a hair more.
//!
//! - **Late by the delay it sweeps round,** which is its sweep and two samples: half a millisecond and a little
//!   at the defaults, 19 ms at the deepest and slowest ([`Facts::latency`], as it's set).
//! - **A triangle's pitch is a square's:** its delay goes at one speed up and one down, so it's two pitches by
//!   turns.
//! - **A new rate takes half a second,** the time once round moving in a straight line. The sweep is as long
//!   as that time, so a rate that jumped would take the delay with it, and the pitch would lurch.

use std::f64::consts::TAU;

use dsp_control::lfo::{At, Lfo, Shape};
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Mark, Memory, Peaks, Ramp, Scale, Shows, Unit, fade, retarget,
    row, samples,
};
use dsp_delay::Delay;

use crate::{DELAY_SECS, VIBRATO_START, start};

#[cfg(test)]
mod tests;

const MIN_HZ: f64 = 0.5;
const MAX_CENTS: f64 = 100.0;
/// What's under the sweep at its nearest, samples: a sample more than a read has to have.
const UNDER: f64 = 2.0;

const SHAPES: [Shape; 2] = [Shape::Sine, Shape::Triangle];

const CONTROLS: &[Control] = &[
    row::switch("in", "ON", "The vibrato in, or out and the sound left as it was", &["out", "in"], 1.0),
    row::value(
        [
            "rate",
            "RATE",
            "How often the pitch goes up and down: a singer's is 5 to 7 Hz, a worn tape's under 1",
        ],
        (MIN_HZ, 12.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::itself(Shows::Rate),
        5.5,
    ),
    row::value(
        [
            "depth",
            "DEPTH",
            "How far the pitch goes either way: 10 cents is hardly there, 30 a singer's, 100 a semitone and seasick",
        ],
        (0.0, MAX_CENTS),
        Scale::Linear,
        (1.0, 10.0),
        Unit::itself(Shows::Cents),
        30.0,
    ),
    row::switch(
        "shape",
        "SHAPE",
        "How it goes: sine rises and falls smoothly, triangle goes from one pitch to the other and back, as a \
         siren's two notes do",
        &["sine", "triangle"],
        0.0,
    ),
];

/// The vibrato's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The vibrato's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Hz.
    pub rate: f64,
    /// Cents, either way.
    pub depth: f64,
    /// What moves the delay: a sine or a triangle. A square, which would jump it, is held to the sine.
    pub shape: Shape,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, rate: 0.0, depth: 0.0, shape: Shape::Sine };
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
            _ => return None,
        })
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "rate" => self.rate = v,
            "depth" => self.depth = v,
            "shape" => self.shape = SHAPES[usize::from(v >= 0.5)],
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
    /// Where in its cycle the wave was at the block's last sample, 0 to 1.
    pub phase: f64,
    /// The delay there, ms.
    pub delay_ms: f64,
}

dsp_control::stage!(Vibrato, Settings, start_at);

/// The vibrato, one channel or two moved together.
pub struct Vibrato {
    rate: f64,
    lines: [Delay; 2],
    lfo: Lfo,
    /// The time once round that the LFO's rate follows, seconds.
    period: Ramp,
    /// The depth, as [`ratio`] has it.
    depth: Ramp,
    shape: Fade<Shape>,
    on: Fade<bool>,
    sent: Settings,
    /// The LFO's place and the delay, samples, at the last sample.
    place: f64,
    delay: f64,
    readouts: Readouts,
    fresh: bool,
}

/// How much faster a sound goes to be `cents` higher, over 1.
fn ratio(cents: f64) -> f64 {
    libm::exp2(cents / 1200.0) - 1.0
}

/// How far a wave at `hz` sweeps the delay either way to bend the pitch by `ratio`, seconds.
#[inline]
fn sweep(shape: Shape, ratio: f64, hz: f64) -> f64 {
    ratio / (if shape == Shape::Triangle { 4.0 } else { TAU } * hz)
}

impl Vibrato {
    /// A vibrato at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Vibrato {
        let s = Settings::default();
        let (slow, over) = (samples(DELAY_SECS, rate), samples(FADE_S, rate));
        let longest = UNDER + 2.0 * sweep(Shape::Triangle, ratio(MAX_CENTS), MIN_HZ) * rate;
        Vibrato {
            rate,
            lines: std::array::from_fn(|_| Delay::new(longest.ceil() as usize + 1)),
            lfo: Lfo::new(s.rate, start(0, VIBRATO_START), rate),
            period: Ramp::new(1.0 / s.rate, slow),
            depth: Ramp::new(ratio(s.depth), slow),
            shape: Fade::new(s.shape, over),
            on: Fade::new(s.on, over),
            sent: s,
            place: 0.0,
            delay: 0.0,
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

    /// What says where the wave starts: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.lfo.start(start(seed, VIBRATO_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is bent as
    /// the whole is, if the rate was steady before. Before anything is run, and started early by what
    /// [`Vibrato::facts`] says it remembers.
    pub fn start_at(&mut self, n: u64) {
        self.lfo.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The rate and the depth move over half a second,
    /// since both move the delay, and the switches crossfade over 10 ms. Allocates nothing; may run on the
    /// audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        let same_rate = s.rate == self.sent.rate;
        self.sent = s;
        if self.fresh {
            self.lfo.jump(s.rate);
            self.period.jump(1.0 / s.rate);
            self.depth.jump(ratio(s.depth));
            self.shape.jump(s.shape);
            self.on.jump(s.on);
            return;
        }
        if !same_rate {
            self.period.retarget(1.0 / s.rate);
        }
        retarget(&mut self.depth, ratio(s.depth));
        self.shape.set(s.shape);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Vibrato::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.period.done() && self.lfo.done() && self.depth.done() && self.shape.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set: out, it isn't late.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        let sweep = sweep(s.shape, ratio(s.depth), s.rate) * self.rate;
        // The furthest back the line is read, and the two samples past it that a read takes.
        let back = libm::ceil(UNDER + 2.0 * sweep) as usize + 2;
        let latency = libm::round(UNDER + sweep) as usize;
        Facts {
            latency,
            tail: back - latency,
            memory: Memory::Short(back),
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
        let delay_ms = 1000.0 * self.delay / self.rate;
        self.readouts = Readouts { in_peak_db, out_peak_db, gr_db: 0.0, phase: self.place, delay_ms };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], peaks: &mut Peaks) -> [f64; C] {
        self.fresh = false;
        if !self.period.done() {
            let period = self.period.advance();
            self.lfo.retarget(if self.period.done() { self.sent.rate } else { 1.0 / period });
        }
        let at = self.lfo.advance();
        let depth = self.depth.advance();
        let delay =
            |at: At, shape: Shape| UNDER + sweep(shape, depth, at.hz) * self.rate * (1.0 + at.wave(shape));
        let (shape_from, shape_to, shape_t) = self.shape.advance();
        let new = delay(at, shape_to);
        let old = if shape_t == 1.0 { new } else { delay(at, shape_from) };
        (self.place, self.delay) = (at.place, new);
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            let line = &mut self.lines[c];
            line.write(x[c]);
            let bent = line.read(new);
            let bent = if shape_t == 1.0 { bent } else { fade(line.read(old), bent, shape_t) };
            let pick = |on: bool| if on { bent } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
