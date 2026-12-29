//! The sound of tape winding (2026-12-28, for Dexter's REW and FF, then vkro's; `RFC-spool.md`): a whir
//! made from the tape's speed and nothing else, so the ear has how fast, which way, and nearly there.
//! None of the recording is in it. *Spooling* is the tape word.
//!
//! ```
//! use synth_spool::{Settings, Spool};
//!
//! let mut whir = Spool::new(48_000.0, 1, &Settings::default());
//! whir.set(8.0); // FF, at 8 times play speed; -8 is REW
//! let ff: Vec<f64> = (0..48_000).map(|_| whir.next()).collect();
//! whir.set(0.0); // STOP: it runs down
//! let down: Vec<f64> = (0..48_000).map(|_| whir.next()).collect();
//! assert!(ff[47_999] != 0.0 && down[47_999] == 0.0 && whir.is_silent());
//! ```
//!
//! **What it's made of.** A sine, for the motors, and white noise through a band-pass four times as high,
//! for the tape and the air. At `v` times play speed, either way:
//!
//! - the tone is `pitch · v^0.4`, so 8x is 1.2 octaves up and 128x is 2.8; REW is a tone lower than FF;
//! - the two together are `level` from 8x up, and 4 dB less for each halving under it.
//!
//! **How it moves.** The speed is followed with a lag of [`LAG_S`], so one given in steps, a block at a time,
//! doesn't step the pitch, and a stop runs down: the pitch and the level fall together, and under 1/64x it's
//! silent, 250 ms after 8x. [`Spool::cut`] ends it in [`CUT_S`] instead, for PLAY and REC.
//!
//! **The same each time:** the noise is from a seed, and the same speeds at the same samples give the same bits
//! at any block size. It's called once a sample. Nothing allocates, so it may run on JACK's thread; silent,
//! it costs a comparison.
//!
//! Written here, not moved. Its figures are starting ones, for Warren's ears to change.

use std::f64::consts::PI;

use dsp_control::{Control, Facts, Kind, RAMP_S, Ramp, Scale, Shows, Unit, samples};
use dsp_svf::{Coef, Svf};
use synth_osc::noise::White;
use synth_osc::{Osc, Shape};

#[cfg(test)]
mod tests;

/// How far behind the speed it follows, in seconds: one pole's time.
pub const LAG_S: f64 = 0.040;
/// How long [`Spool::cut`] takes.
pub const CUT_S: f64 = 0.020;

/// How the tone goes with the speed: this power of it.
const RISE: f64 = 0.4;
/// REW's tone against FF's: a tone lower, 2^(-2/12).
const BACK: f64 = 0.890_898_718_140_339_3;
/// The band's middle against the tone, and its Q.
const BAND: f64 = 4.0;
const BAND_Q: f64 = 1.5;
/// The speed from which it's no louder, and what each halving under it takes off, dB.
const FULL: f64 = 8.0;
const HALVING_DB: f64 = 4.0;
/// Under this it's silent; it fades to that from twice it.
const STILL: f64 = 1.0 / 64.0;
/// The highest the band's middle goes, a part of the rate.
const TOP: f64 = 0.45;
/// The pitch and the levels are worked out once in this many samples, and go in a straight line between.
const EVERY: usize = 16;

const CONTROLS: &[Control] = &[
    Control {
        id: "level",
        short: "LEVEL",
        long: "How loud the whir is at 8 times play speed and over; slower is quieter",
        kind: Kind::Value {
            lo: -60.0,
            hi: -20.0,
            scale: Scale::Linear,
            fine: 1.0,
            coarse: 3.0,
            unit: Unit::itself(Shows::Dbfs),
        },
        default: -36.0,
        detent: -36.0,
    },
    Control {
        id: "pitch",
        short: "PITCH",
        long: "How high its tone is at play speed; it rises as the tape speeds up",
        kind: Kind::Value {
            lo: 90.0,
            hi: 360.0,
            scale: Scale::Log,
            fine: 1.0 / 12.0,
            coarse: 1.0 / 3.0,
            unit: Unit::Hz,
        },
        default: 180.0,
        detent: 180.0,
    },
    Control {
        id: "air",
        short: "AIR",
        long: "How much of it is rushing air, and not the motors' tone: none is a bare tone, all a bare hiss",
        kind: Kind::Value {
            lo: 0.0,
            hi: 1.0,
            scale: Scale::Linear,
            fine: 0.05,
            coarse: 0.2,
            unit: Unit::PART,
        },
        default: 0.6,
        detent: 0.6,
    },
];

/// Its controls. A tool need only offer `level`: the other two are for finding the sound.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// Its settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// The tone and the air together at 8x and over, dBFS.
    pub level: f64,
    /// The tone at play speed, Hz.
    pub pitch: f64,
    /// The air's part of the power, 0 to 1.
    pub air: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { level: 0.0, pitch: 0.0, air: 0.0 };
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
            "level" => self.level,
            "pitch" => self.pitch,
            "air" => self.air,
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
            "level" => self.level = v,
            "pitch" => self.pitch = v,
            "air" => self.air = v,
            _ => return false,
        }
        true
    }
}

/// What's played at a moment: the tone's step of phase, and the two levels, linear.
#[derive(Clone, Copy, Debug, Default)]
struct Sound {
    step: f64,
    tone: f64,
    air: f64,
}

/// The whir, one channel: give both sides the same.
#[derive(Clone, Debug)]
pub struct Spool {
    rate: f64,
    osc: Osc,
    noise: White,
    svf: Svf,
    coef: Coef,
    /// The settings, ramped: the level in dB, the pitch in octaves, the air.
    level: Ramp,
    pitch: Ramp,
    air: Ramp,
    /// The speed it's told, the one it has got to, and what's left of the way to it after [`EVERY`].
    told: f64,
    speed: f64,
    keep: f64,
    /// Now, where it's going, and how far of [`EVERY`] it has got.
    now: Sound,
    to: Sound,
    k: usize,
    /// The samples left of a cut, of how many.
    cutting: usize,
    cut: usize,
}

impl Spool {
    /// Still, at `rate`, its noise from `seed`.
    pub fn new(rate: f64, seed: u64, settings: &Settings) -> Spool {
        let s = settings.held();
        let n = samples(RAMP_S, rate).div_ceil(EVERY);
        Spool {
            rate,
            osc: Osc::new(0.0),
            noise: White::new(seed, 0),
            svf: Svf::new(),
            coef: Coef::new(0.0, 1.0 / BAND_Q),
            level: Ramp::new(s.level, n),
            pitch: Ramp::new(libm::log2(s.pitch), n),
            air: Ramp::new(s.air, n),
            told: 0.0,
            speed: 0.0,
            keep: libm::exp(-(EVERY as f64) / (LAG_S * rate)),
            now: Sound::default(),
            to: Sound::default(),
            k: 0,
            cutting: 0,
            cut: samples(CUT_S, rate).max(1),
        }
    }

    /// What a rack has to know of it.
    pub fn facts() -> Facts {
        Facts::SOURCE
    }

    /// The tape's speed, times play speed: over 0 forwards, under it back, 0 stopped. It's followed with a
    /// lag. Given while it's being cut, it starts again from still once it has been.
    pub fn set(&mut self, speed: f64) {
        self.told = if speed.is_finite() { speed } else { 0.0 };
    }

    /// Ends it in [`CUT_S`], whatever the speed.
    pub fn cut(&mut self) {
        self.told = 0.0;
        if self.speed != 0.0 && self.cutting == 0 {
            self.cutting = self.cut;
        }
    }

    /// Its settings from now on, held to their ranges, and ramped to.
    pub fn settings(&mut self, settings: &Settings) {
        let s = settings.held();
        let still = self.is_silent();
        for (ramp, v) in
            [(&mut self.level, s.level), (&mut self.pitch, libm::log2(s.pitch)), (&mut self.air, s.air)]
        {
            if still {
                ramp.jump(v);
            } else if ramp.target() != v {
                ramp.retarget(v);
            }
        }
    }

    /// Still, and told nothing else: every sample is 0 until it's given a speed.
    #[inline]
    pub fn is_silent(&self) -> bool {
        self.told == 0.0 && self.speed == 0.0
    }

    /// The next sample.
    #[inline]
    #[allow(clippy::should_implement_trait)] // as the group's other sources have it
    pub fn next(&mut self) -> f64 {
        if self.is_silent() {
            return 0.0;
        }
        if self.k == 0 {
            self.work_out();
        }
        self.k += 1;
        let t = self.k as f64 / EVERY as f64;
        let on = |a: f64, b: f64| a + (b - a) * t;
        let tone = self.osc.next(Shape::Sine, on(self.now.step, self.to.step));
        let band = self.svf.run(&self.coef, self.noise.advance()).bp;
        let mut v = on(self.now.tone, self.to.tone) * tone + on(self.now.air, self.to.air) * band;
        if self.k == EVERY {
            (self.now, self.k) = (self.to, 0);
        }
        if self.cutting > 0 {
            self.cutting -= 1;
            v *= self.cutting as f64 / self.cut as f64;
            if self.cutting == 0 {
                self.speed = 0.0;
                self.still();
            }
        } else if self.k == 0 && self.speed == 0.0 {
            self.still();
        }
        v
    }

    /// Nothing sounding, and nothing held to sound later.
    fn still(&mut self) {
        (self.now, self.to, self.k) = (Sound::default(), Sound::default(), 0);
        self.svf.reset();
    }

    /// Where the next [`EVERY`] samples go to.
    fn work_out(&mut self) {
        let (level, pitch, air) = (self.level.advance(), self.pitch.advance(), self.air.advance());
        if self.cutting == 0 {
            let speed = self.told + (self.speed - self.told) * self.keep;
            self.speed = if self.told == 0.0 && speed.abs() < STILL {
                0.0
            } else if (speed - self.told).abs() < 1e-9 {
                self.told
            } else {
                speed
            };
        }
        let v = self.speed.abs();
        if v <= STILL {
            // The pitch stays where it was: there's nothing of it to hear.
            (self.to.tone, self.to.air) = (0.0, 0.0);
            return;
        }
        let way = if self.speed < 0.0 { BACK } else { 1.0 };
        let hz = libm::exp2(pitch + RISE * libm::log2(v)) * way;
        let (g, k) = (libm::tan(PI * (BAND * hz).min(TOP * self.rate) / self.rate), 1.0 / BAND_Q);
        self.coef = Coef::new(g, k);
        // White is a third in power, and this much of it gets through the band.
        let through = g * k / (1.0 + g * (g + k)) / 3.0;
        let db = level + (HALVING_DB * libm::log2(v / FULL)).min(0.0);
        let peak = libm::pow(10.0, db / 20.0) * ((v - STILL) / STILL).min(1.0);
        self.to = Sound {
            step: hz / self.rate,
            tone: peak * (1.0 - air).sqrt(),
            // The band has k at its middle, and a sine's power is half its peak's square.
            air: peak * (0.5 * air / through).sqrt() * k,
        };
        if self.now.tone == 0.0 && self.now.air == 0.0 {
            self.now.step = self.to.step;
        }
    }
}
