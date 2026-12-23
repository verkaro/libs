//! A light and the cell that sees it (2026-12-22, step S9 of the family's `BRIEF-lunchbox-libs.md`): what makes
//! a low-pass gate sound struck. Alone, it's a lag that's quick up and slow down, for any control signal.
//!
//! Written here, not moved.

use synth_osc::fast::exp2;

/// The cell's time on: to 90 parts in 100 of the light, seconds. A starting figure.
pub const ON_S: f64 = 0.005;
/// Its times off, [`Vactrol::short`] and [`Vactrol::long`], in octaves of a second: 250 and 500 ms. Starting
/// figures; the first was 100 ms in the brief, and a ping was a tick (measured 2026-12-22).
pub const SHORT: f64 = -2.0;
pub const LONG: f64 = -1.0;

/// How much faster a bright cell fades than a dim one, less 1. A starting figure.
const UNEVEN: f64 = 3.0;
/// The dim cell's time constants in a time off: `ln((1000 + UNEVEN) / (1 + UNEVEN))`, by [`Vactrol`]'s
/// fade from 1 to a thousandth.
const DIM: f64 = 5.524_456_426_842_045;
/// How long a full light takes to work the cell in, and the dark to rest it: time constants, seconds.
/// Starting figures.
const WORK_S: f64 = 0.2;
const REST_S: f64 = 2.0;
/// Dimmer than this is dark.
const FLOOR: f64 = 1e-6;
/// This near the light, going up, it's there.
const NEAR: f64 = 1e-9;

/// A time as it was given, and in seconds: worked out only when it changes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Time {
    octaves: f64,
    secs: f64,
}

impl Time {
    fn new(octaves: f64) -> Time {
        Time { octaves, secs: exp2(octaves) }
    }

    /// One that isn't a finite number is as if it hadn't moved.
    #[inline]
    fn at(&mut self, octaves: f64) -> f64 {
        if octaves != self.octaves && octaves.is_finite() {
            *self = Time::new(octaves);
        }
        self.secs
    }
}

/// A light and the cell that sees it: quick to come up, slow to fade, and slower the longer it was lit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vactrol {
    /// The time off, from full to a thousandth, of a cell that has rested, in octaves of a second.
    pub short: f64,
    /// And of one that has been lit for long.
    pub long: f64,
    times: [Time; 2],
    rate: f64,
    /// What a sample covers: of the way up, of the way to worked in, of the way to rested.
    on: f64,
    work: f64,
    rest: f64,
    level: f64,
    /// 0 rested, 1 worked in.
    worked: f64,
}

/// The light a control signal is: 0 to 1, and what isn't a number is dark.
#[inline]
fn lit(cv: f64) -> f64 {
    if cv >= FLOOR { cv.min(1.0) } else { 0.0 }
}

/// The part of the way left that a sample covers.
fn step(tau: f64, rate: f64) -> f64 {
    -libm::expm1(-1.0 / (tau * rate))
}

impl Vactrol {
    /// Dark and rested, to run at `rate` samples a second.
    pub fn new(rate: f64) -> Vactrol {
        Vactrol {
            short: SHORT,
            long: LONG,
            times: [Time::new(SHORT), Time::new(LONG)],
            rate,
            on: step(ON_S / std::f64::consts::LN_10, rate),
            work: step(WORK_S, rate),
            rest: step(REST_S, rate),
            level: 0.0,
            worked: 0.0,
        }
    }

    pub fn level(&self) -> f64 {
        self.level
    }

    /// At a light of `cv` at once, as if it had been lit by it for good.
    pub fn jump(&mut self, cv: f64) {
        self.level = lit(cv);
        let (work, rest) = (self.level * self.work, (1.0 - self.level) * self.rest);
        self.worked = work / (work + rest);
    }

    /// The next sample's level, 0 to 1. `cv` is the light, held to 0 to 1; what isn't a number is dark.
    #[inline]
    pub fn next(&mut self, cv: f64) -> f64 {
        let light = lit(cv);
        let gap = self.level - light;
        if gap < 0.0 {
            self.level = if gap > -NEAR { light } else { self.level - self.on * gap };
        } else if gap > 0.0 {
            // d' = −r·d·(1 + UNEVEN·d), solved exactly, so its time doesn't hang on the rate.
            let [short, long] = [self.times[0].at(self.short), self.times[1].at(self.long)];
            let secs = short + (long - short) * self.worked;
            let kept = libm::exp(-DIM / (secs * self.rate));
            let left = gap * kept / (1.0 + UNEVEN * gap * (1.0 - kept));
            self.level = if left < FLOOR { light } else { light + left };
        }
        self.worked += light * self.work * (1.0 - self.worked) - (1.0 - light) * self.rest * self.worked;
        if self.worked < NEAR {
            self.worked = 0.0;
        }
        self.level
    }
}
