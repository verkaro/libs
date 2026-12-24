//! A function generator (2026-12-22, for lunchbox; the family's `BRIEF-lunchbox-libs.md`, step S4):
//! one part that rises and falls, each at a time and in a curve of its own, and is a slew, an
//! envelope or an LFO by what starts it. It's a Buchla 281's or a Serge dual slope's idea, as
//! commonly described.
//!
//! **What a time means.** It's given in octaves of a second (0 is 1 s, −1 is half that), and may
//! move every sample.
//!
//! - From end to end, 0 to 1 or back, it's the whole way, whatever the curve. So a cycle lasts its
//!   rise and its fall together. From part of the way there's less to go, and it takes less.
//! - In a slew, a linear time is for each 1 the input moves (an octave, for a pitch). An exponential
//!   one covers 99 parts in 100 of any distance, as [`crate::Glide`]'s does, and gives its bits. A
//!   logarithmic one is for the whole of any distance.
//!
//! An RC's curve never arrives, and its mirror would never leave, so from end to end both aim, or
//! start, 1 part in 99 past the end. "99 parts in 100" of that is the end itself.
//!
//! **A cycle keeps its time between samples.** A turn falls inside a sample, and what's left of the
//! sample goes to the way back, so the period isn't rounded to whole samples and doesn't drift. A
//! peak between two samples is passed, not landed on: the highest sample may be a little under 1.
//! Its corners aren't rounded as [`synth_osc::Osc`]'s are, so at a pitch that's heard it folds back.
//!
//! **A logarithmic slew sets off slowly each time it catches its input,** so one that keeps moving is
//! followed in swells: behind a steady climb it falls back by as much as the climb does in 0.8 of its
//! time, then catches up, about every 1.4 times (measured 2026-12-22). Linear and exponential follow
//! smoothly.
//!
//! Written here, not moved.

use dsp_control::{Control, Facts, Kind, Law, Scale, Shows, Unit};
use synth_clock::Edge;
use synth_osc::fast::exp2;

use crate::{COVER, step};

/// What starts a rise and a fall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The input does: it's followed, up at the rise's time and down at the fall's.
    #[default]
    Slew,
    /// A gate going high does: up to 1, then down to 0, however long the gate is.
    Transient,
    /// The gate does: up to 1 and held there while it's high, down to 0 when it drops.
    Sustained,
    /// Nothing has to: at the bottom it rises again.
    Cycle,
}

/// The shape of a rise or a fall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Curve {
    /// The same speed all the way.
    #[default]
    Linear,
    /// A capacitor's: fast at first, slower as it nears the end.
    Exp,
    /// The mirror of that: slow at first, fastest at the end.
    Log,
}

/// How far past an end a curve aims, as a part of the way: 99 parts in 100 of the way there is the
/// end.
const PAST: f64 = 1.0 / 99.0;

/// This near its end, it's there: [`crate::Glide`]'s figure.
const NEAR: f64 = 1e-9;

/// What a sample gives.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Out {
    pub level: f64,
    /// A rise ended in this sample. A slew's ends where it catches its input.
    pub top: bool,
    /// A fall did.
    pub bottom: bool,
}

/// A curve's time as steps, worked out only when either changes.
#[derive(Clone, Copy, Debug)]
struct Speed {
    curve: Curve,
    octaves: f64,
    /// The part of the time that a sample is.
    pace: f64,
    /// What a whole sample covers: of 1 for a line, of what's left for an RC, of what's gone for
    /// its mirror.
    step: f64,
}

impl Speed {
    fn new(curve: Curve, octaves: f64, rate: f64) -> Speed {
        let secs = exp2(octaves);
        let n = secs * rate;
        let pace = if n > 0.0 { 1.0 / n } else { f64::INFINITY };
        let step = match curve {
            Curve::Linear => pace,
            Curve::Exp => step(secs / COVER, rate),
            Curve::Log => libm::expm1(COVER * pace),
        };
        Speed { curve, octaves, pace, step }
    }

    #[inline]
    fn set(&mut self, curve: Curve, octaves: f64, rate: f64) {
        if octaves != self.octaves || curve != self.curve {
            *self = Speed::new(curve, octaves, rate);
        }
    }

    /// From `level` toward the leg's end for `left` of a sample: where that comes to, and if it's
    /// the end, how much of the sample it took.
    #[inline]
    fn run(&self, level: f64, leg: &Leg, left: f64) -> (f64, Option<f64>) {
        let way = leg.end - level;
        let gap = way.abs();
        if gap == 0.0 {
            return (leg.end, Some(0.0));
        }
        let part = match self.curve {
            _ if left == 1.0 => self.step,
            Curve::Linear => self.pace * left,
            Curve::Exp => -libm::expm1(-COVER * self.pace * left),
            Curve::Log => libm::expm1(COVER * self.pace * left),
        };
        let by = match self.curve {
            Curve::Linear => part,
            Curve::Exp => part * (gap + leg.aim),
            Curve::Log => part * (leg.gone + leg.behind),
        };
        let to = level + by.copysign(way);
        if by < gap && (leg.end - to).abs() >= NEAR {
            return (to, None);
        }
        let took = match self.curve {
            Curve::Linear => gap / self.pace,
            Curve::Exp => libm::log((gap + leg.aim) / leg.aim) / (COVER * self.pace),
            Curve::Log => {
                let from = leg.gone + leg.behind;
                libm::log((from + gap) / from) / (COVER * self.pace)
            }
        };
        (leg.end, Some(took.min(left)))
    }
}

/// Where a rise or a fall is going, and what its curve goes by.
struct Leg {
    end: f64,
    /// How far it is from where it began.
    gone: f64,
    /// How far past the end an RC aims.
    aim: f64,
    /// How far behind the beginning its mirror set off from.
    behind: f64,
}

/// A function generator. What it does may be changed as it runs: it goes on from the level it's at.
#[derive(Clone, Copy, Debug)]
pub struct Slope {
    pub mode: Mode,
    /// The rise's curve.
    pub rise: Curve,
    /// The fall's.
    pub fall: Curve,
    rate: f64,
    up: Speed,
    down: Speed,
    level: f64,
    /// Where a slew last stood still or turned.
    from: f64,
    /// On the way to 1, or held there. Never in a slew.
    rising: bool,
    gate: Edge,
}

impl Slope {
    /// At 0 and at rest, to run at `rate` samples a second.
    pub fn new(mode: Mode, rise: Curve, fall: Curve, rate: f64) -> Slope {
        Slope {
            mode,
            rise,
            fall,
            rate,
            up: Speed::new(rise, 0.0, rate),
            down: Speed::new(fall, 0.0, rate),
            level: 0.0,
            from: 0.0,
            rising: false,
            gate: Edge::default(),
        }
    }

    pub fn level(&self) -> f64 {
        self.level
    }

    /// What a rack has to know of it as it's set, with those times, in octaves of a second. Its tail is how
    /// long after its gate, or its input, drops from 1: the fall, and before that the rise a transient
    /// still has to go. One that cycles never stops, and so has none.
    pub fn facts(&self, rise: f64, fall: f64) -> Facts {
        let secs = match self.mode {
            Mode::Cycle => return Facts::SOURCE,
            Mode::Transient => exp2(rise) + exp2(fall),
            // To a thousandth, where its time is to a hundredth.
            Mode::Slew if self.fall == Curve::Exp => 1.5 * exp2(fall),
            Mode::Slew | Mode::Sustained => exp2(fall),
        };
        Facts { tail: libm::ceil(secs * self.rate) as usize, ..Facts::SOURCE }
    }

    /// At `level`, at once, as if it had come to rest there. Outside a slew, anything but 0 then falls.
    pub fn jump(&mut self, level: f64) {
        (self.level, self.from, self.rising) = (level, level, false);
    }

    /// Makes the next sample work its steps out again, for a test.
    #[cfg(test)]
    pub(crate) fn forget(&mut self) {
        (self.up.octaves, self.down.octaves) = (f64::NAN, f64::NAN);
    }

    /// The next sample. `rise` and `fall` are times, in octaves of a second. `input` is only a slew's,
    /// and one that isn't a finite number is as if it had stopped at the level. `gate` is only
    /// [`Mode::Transient`]'s and [`Mode::Sustained`]'s, read as [`Edge`] does: high from 0.6 up, low again
    /// from 0.4 down.
    #[inline]
    pub fn next(&mut self, input: f64, gate: f64, rise: f64, fall: f64) -> Out {
        self.up.set(self.rise, rise, self.rate);
        self.down.set(self.fall, fall, self.rate);
        let edges = self.gate.next(gate);
        match self.mode {
            Mode::Slew => return self.slew(input),
            Mode::Transient => self.rising |= edges.rose.is_some(),
            Mode::Sustained => self.rising = self.gate.high(),
            Mode::Cycle => {}
        }
        self.travel()
    }

    fn slew(&mut self, input: f64) -> Out {
        self.rising = false;
        let end = if input.is_finite() { input } else { self.level };
        let way = end - self.level;
        if way == 0.0 || way * (self.level - self.from) < 0.0 {
            self.from = self.level;
        }
        let gone = (self.level - self.from).abs();
        let leg = Leg { end, gone, aim: 0.0, behind: (gone + way.abs()) * PAST };
        let speed = if way > 0.0 { &self.up } else { &self.down };
        let (level, there) = speed.run(self.level, &leg, 1.0);
        self.level = level;
        if there.is_some() {
            self.from = level;
        }
        Out { level, top: there.is_some() && way > 0.0, bottom: there.is_some() && way < 0.0 }
    }

    /// Between 0 and 1, and round again within the sample if that's where it turns.
    fn travel(&mut self) -> Out {
        let (mut out, mut left) = (Out::default(), 1.0);
        // A cycle shorter than a sample would never be done: it goes round once, about.
        for _ in 0..4 {
            let (speed, start, end) = if self.rising { (&self.up, 0.0, 1.0) } else { (&self.down, 1.0, 0.0) };
            let leg = Leg { end, gone: (self.level - start).abs(), aim: PAST, behind: PAST };
            let moved = self.level != end;
            let (level, there) = speed.run(self.level, &leg, left);
            self.level = level;
            let Some(took) = there else { break };
            out.top |= moved && self.rising;
            out.bottom |= moved && !self.rising;
            match self.mode {
                Mode::Cycle => self.rising = !self.rising,
                Mode::Transient if self.rising => self.rising = false,
                _ => break,
            }
            left -= took;
            if left < NEAR {
                break;
            }
        }
        self.from = self.level;
        out.level = self.level;
        out
    }
}

/// The controls' shortest and longest times, 1 ms and 10 minutes, in octaves of a second. Starting figures:
/// [`Slope::next`] takes any.
const SHORTEST: f64 = -9.965_784_284_662_087;
const LONGEST: f64 = 9.228_818_690_495_881;

/// A control that's a time, 1 ms to 10 minutes, its value in octaves of a second: this crate's own, and for a part
/// elsewhere that takes a time as [`Slope::next`] does.
pub const fn time(id: &'static str, short: &'static str, long: &'static str, default: f64) -> Control {
    Control {
        id,
        short,
        long,
        kind: Kind::Value {
            lo: SHORTEST,
            hi: LONGEST,
            scale: Scale::Linear,
            fine: 0.01,
            coarse: 0.5,
            unit: Unit::Dial(Law { shows: Shows::Seconds, value: exp2, dial: libm::log2 }),
        },
        default,
        detent: default,
    }
}

const fn curve(id: &'static str, short: &'static str, long: &'static str) -> Control {
    let kind = Kind::Switch { positions: &["linear", "exponential", "logarithmic"], ratios: false };
    Control { id, short, long, kind, default: 0.0, detent: 0.0 }
}

const CONTROLS: &[Control] = &[
    Control {
        id: "mode",
        short: "MODE",
        long: "What it does: slew smooths its input, rising and falling no faster than its times; \
               transient rises and falls once each time a gate starts, for a pluck or a strike; \
               sustained rises while a gate is held, stays up, and falls when it's let go; cycle rises \
               and falls over and over by itself, for vibrato, tremolo or a sweep",
        kind: Kind::Switch { positions: &["slew", "transient", "sustained", "cycle"], ratios: false },
        default: 0.0,
        detent: 0.0,
    },
    time(
        "rise",
        "RISE",
        "How long it takes to go up, as a time (`20 ms`, `1.5 s`): short is a hard start, long a swell. \
         In cycle, the rise and the fall together are the time of one round",
        -3.32,
    ),
    curve(
        "rise.curve",
        "RISE CRV",
        "How it goes up: linear, steadily; exponential, fast at first and easing into the top; \
         logarithmic, slow at first and rushing at the top",
    ),
    time(
        "fall",
        "FALL",
        "How long it takes to come down, as a time (`400 ms`, `3 s`): short is a tick, long a fade that \
         lingers",
        -1.32,
    ),
    curve(
        "fall.curve",
        "FALL CRV",
        "How it comes down: linear, steadily; exponential, fast at first with a long tail, as most \
         struck things fade; logarithmic, slow at first and then dropping away",
    ),
];

/// A slope's controls. A switch's positions are in the order of [`Mode`]'s and [`Curve`]'s; a time's
/// value is in octaves of a second, as [`Slope::next`] takes it.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
