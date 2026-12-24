//! The ensemble: one sound made three, each late by about 10 ms and swept by a slow and a fast LFO, a third
//! of a cycle apart, and set left, middle and right. Its lines are clean, or bucket brigades. At its defaults
//! it's solana's ([`crate::parts::ensemble`] and [`crate::parts::bbd`]).
//!
//! - **One channel in, two out.** [`Ensemble::process2`] takes the one in both and hears the left. Two that
//!   differ aren't folded here: a chain is told by [`Facts::channels`], and refuses them or folds them first
//!   (the brief's choice 12).
//! - **Not late:** with no dry sound by default, the lines are the sound.
//! - **A bucket brigade's clock has counted every sample before,** so a part of a file with `line` at bucket is
//!   run from the file's start ([`Memory::FromStart`]). Clean, a part is the whole's.

use dsp_control::lfo::Lfo;
use dsp_control::{
    Aliasing, Channels, Control, FADE_S, Facts, Fade, MEMORY_DB, Mark, Memory, Scale, TAIL_DB, Unit, ring,
    samples,
};

use crate::blend::{Blend, Peaks, fade, retarget};
use crate::parts::bbd::{self, Bbd};
use crate::parts::ensemble::{
    BASE_SECS, FAST_HZ, FAST_SECS, LINES, Lines, MAX_DEPTH, SLOW_HZ, SLOW_SECS, dark, sides,
};
use crate::{FAST_START, SLOW_START, row, start};

#[cfg(test)]
mod tests;

const CONTROLS: &[Control] = &[
    row::switch(
        "in",
        "ON",
        "The ensemble in, or out and the sound left as it was, the same on both sides",
        &["out", "in"],
        1.0,
    ),
    row::value(
        [
            "depth",
            "DEPTH",
            "How far the three drift out of tune with each other: 1 is a string machine's, 2 is seasick, and at 0 \
             they stand still and sound hollow",
        ],
        (0.0, MAX_DEPTH),
        Scale::Linear,
        (0.05, 0.25),
        Unit::Plain,
        1.0,
    ),
    row::switch(
        "line",
        "LINE",
        "What the three go through: clean, or bucket, the chips an old string machine had, duller and a little \
         rough when it's loud",
        &["clean", "bucket"],
        0.0,
    ),
    row::mix(
        "How much of what's heard is the ensemble: 100 % is all of it, as a string machine has it, and 0 % the sound \
         as it came in, the same on both sides",
        100.0,
    ),
];

/// The ensemble's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// What the three lines are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Line {
    #[default]
    Clean,
    /// Bucket brigades.
    Bucket,
}

/// The ensemble's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// 0 to 2: 1 is solana's.
    pub depth: f64,
    pub line: Line,
    /// Per cent the ensemble, 0 to 100, equal in power.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, depth: 0.0, line: Line::Clean, mix: 0.0 };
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
            "depth" => self.depth,
            "line" => f64::from(u8::from(self.line == Line::Bucket)),
            "mix" => self.mix,
            _ => return None,
        })
    }

    /// Sets a control by its id, held to its range. False if there's none such.
    pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
        match dsp_control::find(CONTROLS, id) {
            Some(c) => self.put(id, c.clamp(v)),
            None => false,
        }
    }

    /// Every control held to its range.
    pub fn held(&self) -> Settings {
        let mut s = *self;
        for c in CONTROLS {
            let v = s.get(c.id).unwrap_or(c.default);
            s.put(c.id, c.clamp(v));
        }
        s
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "depth" => self.depth = v,
            "line" => self.line = if v >= 0.5 { Line::Bucket } else { Line::Clean },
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
    /// Where in its cycle the slow sweep was at the block's last sample, 0 to 1.
    pub phase: f64,
    /// Each line's delay there, ms, left to right.
    pub delay_ms: [f64; LINES],
}

dsp_control::stage!(Ensemble, Settings, start_at);

/// The ensemble.
pub struct Ensemble {
    rate: f64,
    lines: Lines,
    /// Fed whether it's heard or not, so a switch to it has something to go to.
    bbd: Bbd,
    slow: Lfo,
    fast: Lfo,
    line: Fade<Line>,
    blend: Blend,
    on: Fade<bool>,
    sent: Settings,
    /// The slow LFO's place at the last sample.
    place: f64,
    readouts: Readouts,
    fresh: bool,
}

impl Ensemble {
    /// An ensemble at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Ensemble {
        let s = Settings::default();
        let over = samples(FADE_S, rate);
        Ensemble {
            rate,
            lines: Lines::new(rate, s.depth),
            bbd: Bbd::new(rate),
            slow: Lfo::new(SLOW_HZ, start(0, SLOW_START), rate),
            fast: Lfo::new(FAST_HZ, start(0, FAST_START), rate),
            line: Fade::new(s.line, over),
            blend: Blend::new(s.mix, rate),
            on: Fade::new(s.on, over),
            sent: s,
            place: 0.0,
            readouts: Readouts {
                in_peak_db: -300.0,
                out_peak_db: -300.0,
                gr_db: 0.0,
                phase: 0.0,
                delay_ms: [0.0; LINES],
            },
            fresh: true,
        }
    }

    /// What says where the sweeps start: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.slow.start(start(seed, SLOW_START));
        self.fast.start(start(seed, FAST_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is swept as
    /// the whole is. Before anything is run, and started early by what [`Ensemble::facts`] says it
    /// remembers: all of it, for the bucket brigades.
    pub fn start_at(&mut self, n: u64) {
        self.slow.start_at(n);
        self.fast.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The depth moves over half a second, the mix
    /// ramps over 5 ms, and the switches crossfade over 10 ms. Allocates nothing; may run on the audio
    /// thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        if self.fresh {
            self.lines.depth.jump(s.depth);
            self.line.jump(s.line);
            self.blend.jump(s.mix);
            self.on.jump(s.on);
            return;
        }
        retarget(&mut self.lines.depth, s.depth);
        self.line.set(s.line);
        self.blend.set(s.mix);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Ensemble::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lines.depth.done() && self.line.done() && self.blend.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        // The furthest back a line is read, and the two samples past it that a read takes.
        let back = libm::ceil((BASE_SECS + s.depth * (SLOW_SECS + FAST_SECS)) * self.rate) as usize + 2;
        // 20 dB more for each filter, since two poles in one place fall slower than one.
        let clean = |db: f64| back + ring(dark(self.rate).pole(), db - 20.0);
        let through = Facts { channels: Channels::OneToTwo, mark: Mark::Off, ..Facts::THROUGH };
        match s.line {
            Line::Clean => Facts {
                tail: clean(TAIL_DB),
                memory: Memory::Short(clean(MEMORY_DB)),
                // What a moving read leaves of the images either side of it.
                aliasing: Aliasing::Fault,
                ..through
            },
            Line::Bucket => Facts {
                tail: back
                    + 2 * ring(bbd::corner(self.rate).pole(), TAIL_DB - 20.0)
                    + ring(bbd::blocker(self.rate).a1, TAIL_DB - 20.0),
                memory: Memory::FromStart,
                // What's over half the clock's rate folds, as it did in the chips.
                aliasing: Aliasing::Effect,
                ..through
            },
        }
    }

    pub fn readouts(&self) -> Readouts {
        self.readouts
    }

    /// One channel, in place: the left of what comes out. [`Ensemble::process2`] is the whole of it.
    pub fn process(&mut self, x: &mut [f64]) {
        let mut peaks = Peaks::default();
        for v in x.iter_mut() {
            [*v] = self.tick([*v], &mut peaks);
        }
        self.read(peaks);
    }

    /// Two channels, in place: the same sound in both, the left of them heard, and its two sides out. Out, each
    /// is left as it was.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        let mut peaks = Peaks::default();
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            [*a, *b] = self.tick([*a, *b], &mut peaks);
        }
        self.read(peaks);
    }

    fn read(&mut self, peaks: Peaks) {
        let (in_peak_db, out_peak_db) = peaks.db();
        let delay_ms = self.lines.delays.map(|d| 1000.0 * d / self.rate);
        self.readouts = Readouts { in_peak_db, out_peak_db, gr_db: 0.0, phase: self.place, delay_ms };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], peaks: &mut Peaks) -> [f64; C] {
        self.fresh = false;
        self.place = self.slow.advance().place;
        let fast = self.fast.advance().place;
        let clean = sides(self.lines.taps(x[0], self.place, fast));
        let bucket = self.bbd.next(x[0], self.lines.delays);
        let (line_from, line_to, line_t) = self.line.advance();
        let gains = self.blend.advance();
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            let of = |(l, r): (f64, f64)| if c == 0 { l } else { r };
            let by = |line: Line| of(if line == Line::Bucket { bucket } else { clean });
            let wet = gains.of(x[0], fade(by(line_from), by(line_to), line_t));
            let pick = |on: bool| if on { wet } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
