//! The phaser: the sound with itself put through a row of all-passes, which change nothing but its phase, all
//! turning about one corner that sweeps.
//!
//! Each stage turns a frequency by up to half a cycle, a quarter at the corner. Where the row's turned it by an
//! odd number of halves, the two cancel: `N` stages make `N/2` notches, at
//! `(fs/π)·atan(tan(π·corner/fs)·tan((2k + 1)π / 2N))`. Unlike a flanger's they aren't evenly spaced, and there
//! are only a few.
//!
//! - **The corner sweeps in octaves,** from `low` to `high`, so it's as quick at the bottom as at the top.
//! - **Feedback** goes from the last stage to the first with no delay on the way: each sample is worked out with
//!   its own feedback in it, so the peaks are where the arithmetic says at any rate. At half and half they
//!   rise to `½ + ½/(1 − g)`, the one at the very bottom too: 14.8 dB at 90 %.
//! - **Not late:** the sound as it came in is there at once.

use dsp_biquad::First;
use dsp_control::lfo::{Lfo, Shape};
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, MEMORY_DB, Mark, Memory, Peaks, RAMP_S, Ramp, Scale, Shows,
    TAIL_DB, Unit, fade, retarget, row, samples, settle,
};

use crate::blend::{Blend, Share};
use crate::{PHASER_START, start};

#[cfg(test)]
mod tests;

const MOST: usize = 12;
const STAGES: &[&str] = &["2", "4", "6", "8", "10", "12"];

const CONTROLS: &[Control] = &[
    row::switch("in", "ON", "The phaser in, or out and the sound left as it was", &["out", "in"], 1.0),
    row::switch(
        "stages",
        "STAGES",
        "How many times its phase is turned: every two cut one more hollow in the sound, so 4 is a gentle swirl and 12 \
         a thick one",
        STAGES,
        1.0,
    ),
    row::value(
        ["rate", "RATE", "How often it sweeps up and down: 0.3 Hz is a slow swirl, over 2 a wobble"],
        (0.02, 5.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::itself(Shows::Rate),
        0.3,
    ),
    row::value(
        ["low", "LOW", "Where the sweep turns at the bottom; the same as the top holds it still"],
        (50.0, 10_000.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::Hz,
        200.0,
    ),
    row::value(
        ["high", "HIGH", "Where the sweep turns at the top"],
        (50.0, 10_000.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::Hz,
        2_000.0,
    ),
    row::value(
        [
            "feedback",
            "FEEDBACK",
            "How much goes round again: more is sharper and more like a voice, and lifts the bottom too",
        ],
        (0.0, 90.0),
        Scale::Linear,
        (1.0, 10.0),
        Unit::itself(Shows::Percent),
        0.0,
    ),
    row::mix(
        "How much of what's heard has been turned: at 50 % the hollows are deepest, 100 % alone has none and only \
         wavers a little, and 0 % is the sound as it came in",
        50.0,
    ),
];

/// The phaser's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The phaser's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Even, 2 to 12.
    pub stages: usize,
    /// Hz.
    pub rate: f64,
    /// Where the corner turns, Hz. The wrong way round, it sweeps the same ground the other way.
    pub low: f64,
    pub high: f64,
    /// Per cent, 0 to 90.
    pub feedback: f64,
    /// Per cent turned, 0 to 100, equal in gain.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, stages: 0, rate: 0.0, low: 0.0, high: 0.0, feedback: 0.0, mix: 0.0 };
        for c in CONTROLS {
            s.put(c.id, c.default);
        }
        s
    }
}

dsp_control::by_id!(Settings, CONTROLS);

impl Settings {
    /// The value of a control, by its id. The stages' is its position: 0 for 2 of them, 5 for 12.
    pub fn get(&self, id: &str) -> Option<f64> {
        Some(match id {
            "in" => f64::from(u8::from(self.on)),
            "stages" => (self.stages / 2) as f64 - 1.0,
            "rate" => self.rate,
            "low" => self.low,
            "high" => self.high,
            "feedback" => self.feedback,
            "mix" => self.mix,
            _ => return None,
        })
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "stages" => self.stages = 2 * (v as usize + 1),
            "rate" => self.rate = v,
            "low" => self.low = v,
            "high" => self.high = v,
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
    /// The corner there, Hz.
    pub corner_hz: f64,
}

/// A row of all-passes, one channel's: each holds what its next sample out has of the ones before.
#[derive(Clone, Copy, Debug)]
struct Row([f64; MOST]);

impl Row {
    /// The next sample through the first `n`, `g` of what comes out fed back into what goes in. Each stage
    /// is `(a + z⁻¹) / (1 + a·z⁻¹)`, `a` this sample's.
    #[inline]
    fn next(&mut self, x: f64, n: usize, a: f64, g: f64) -> f64 {
        let stages = &mut self.0[..n];
        // What comes out is `through · in + rest`, and `in` has what comes out in it.
        let (through, rest) = stages.iter().fold((1.0, 0.0), |(t, r), s| (t * a, r * a + s));
        let mut v = x + g * ((through * x + rest) / (1.0 - g * through));
        for s in stages {
            let y = a * v + *s;
            *s = settle(v - a * y);
            v = y;
        }
        v
    }
}

/// How many samples until all that a row of `n` stages turning at `corner` remembers of a sound at full scale is
/// `db` down, at most. What it gives back after `k` samples is no more than `most(r)·rᵏ` for any `r` between
/// its slowest pole and 1, `most` being its gain on that circle, which for these is at `r` itself; the sum of
/// those is a geometric one. The best `r` is looked for.
fn remembers(n: usize, corner: f64, g: f64, rate: f64, db: f64) -> usize {
    let a = First::allpass(corner, rate).b0;
    let least = libm::pow(10.0, db / 20.0);
    let best = (1..400)
        .filter_map(|k| {
            // From the stages' own pole, −a, up to 1, closer and closer: with feedback the slowest pole is a
            // hundredth or less as far from 1 as theirs.
            let r = 1.0 - (1.0 + a) * libm::pow(10.0, -f64::from(k) / 80.0);
            let row = libm::pow((a * r + 1.0) / (r + a), n as f64);
            // Past the slowest pole the loop's gain is over 1.
            (g * row < 1.0).then(|| {
                let most = row / (1.0 - g * row);
                libm::log(least * (1.0 - r) / most) / libm::log(r)
            })
        })
        .fold(f64::MAX, f64::min);
    libm::ceil(best) as usize
}

dsp_control::stage!(Phaser, Settings, start_at);

/// The phaser, one channel or two swept together.
pub struct Phaser {
    rate: f64,
    lfo: Lfo,
    /// Octaves of 1 Hz.
    low: Ramp,
    high: Ramp,
    /// 0 to 0.9.
    feedback: Ramp,
    stages: Fade<usize>,
    /// How many `now` has.
    n: usize,
    /// Each channel's row, and the one that's faded from.
    now: [Row; 2],
    was: [Row; 2],
    blend: Blend,
    on: Fade<bool>,
    sent: Settings,
    /// The LFO's place and the corner, Hz, at the last sample.
    place: f64,
    corner: f64,
    readouts: Readouts,
    fresh: bool,
}

impl Phaser {
    /// A phaser at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Phaser {
        let s = Settings::default();
        let (ramp, over) = (samples(RAMP_S, rate), samples(FADE_S, rate));
        Phaser {
            rate,
            lfo: Lfo::new(s.rate, start(0, PHASER_START), rate),
            low: Ramp::new(libm::log2(s.low), ramp),
            high: Ramp::new(libm::log2(s.high), ramp),
            feedback: Ramp::new(s.feedback / 100.0, ramp),
            stages: Fade::new(s.stages, over),
            n: s.stages,
            now: [Row([0.0; MOST]); 2],
            was: [Row([0.0; MOST]); 2],
            blend: Blend::new(Share::Gain, s.mix, rate),
            on: Fade::new(s.on, over),
            sent: s,
            place: 0.0,
            corner: 0.0,
            readouts: Readouts {
                in_peak_db: -300.0,
                out_peak_db: -300.0,
                gr_db: 0.0,
                phase: 0.0,
                corner_hz: 0.0,
            },
            fresh: true,
        }
    }

    /// What says where the sweep starts: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.lfo.start(start(seed, PHASER_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is swept as
    /// the whole is, if the rate was steady before. Before anything is run, and started early by what
    /// [`Phaser::facts`] says it remembers.
    pub fn start_at(&mut self, n: u64) {
        self.lfo.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The rate glides over 10 ms, the corners ramp in
    /// octaves and the feedback and the mix in amplitude over 5 ms, and the rest crossfade over 10 ms.
    /// Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        let (low, high, feedback) = (libm::log2(s.low), libm::log2(s.high), s.feedback / 100.0);
        if self.fresh {
            self.lfo.jump(s.rate);
            self.low.jump(low);
            self.high.jump(high);
            self.feedback.jump(feedback);
            self.stages.jump(s.stages);
            self.blend.jump(s.mix);
            self.on.jump(s.on);
            return;
        }
        self.lfo.retarget(s.rate);
        retarget(&mut self.low, low);
        retarget(&mut self.high, high);
        retarget(&mut self.feedback, feedback);
        self.stages.set(s.stages);
        self.blend.set(s.mix);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Phaser::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lfo.done()
            && self.low.done()
            && self.high.done()
            && self.feedback.done()
            && self.stages.done()
            && self.blend.done()
            && self.on.done()
    }

    /// What a chain has to know of it, as last set. It's by the lowest the corner goes, where it's slowest to
    /// forget: with feedback, for seconds.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        let down = |db: f64| remembers(s.stages, s.low.min(s.high), s.feedback / 100.0, self.rate, db);
        Facts {
            tail: down(TAIL_DB),
            memory: Memory::Short(down(MEMORY_DB)),
            mark: Mark::Off,
            // A corner that moves puts lines beside a tone, as far off as it sweeps fast, and no images.
            aliasing: Aliasing::None,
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
        self.readouts =
            Readouts { in_peak_db, out_peak_db, gr_db: 0.0, phase: self.place, corner_hz: self.corner };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], peaks: &mut Peaks) -> [f64; C] {
        self.fresh = false;
        let at = self.lfo.advance();
        let (low, high) = (self.low.advance(), self.high.advance());
        self.place = at.place;
        self.corner = libm::exp2(low + (high - low) * (0.5 + 0.5 * at.wave(Shape::Sine)));
        let a = First::allpass(self.corner, self.rate).b0;
        let feedback = self.feedback.advance();
        let (n_from, n_to, n_t) = self.stages.advance();
        if n_to != self.n {
            // The new row goes on from what the old one remembers, as far as it has the same stages.
            self.was = self.now;
            self.now.iter_mut().for_each(|row| row.0[n_to.min(self.n)..].fill(0.0));
            self.n = n_to;
        }
        let gains = self.blend.advance();
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            let mut turned = self.now[c].next(x[c], n_to, a, feedback);
            if n_t != 1.0 {
                turned = fade(self.was[c].next(x[c], n_from, a, feedback), turned, n_t);
            }
            let phased = gains.of(x[c], turned);
            let pick = |on: bool| if on { phased } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
