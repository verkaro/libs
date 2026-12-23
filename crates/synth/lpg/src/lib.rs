//! A low-pass gate (2026-12-22, for lunchbox, a modular synth on the command line; the family's
//! `BRIEF-lunchbox-libs.md`, step S9): a light shines on a cell, a [`Vactrol`], and the cell opens a low-pass
//! and a gain together. It opens quickly and shuts slowly, the top first, as a struck thing dies away, so a
//! quick ping on a plain tone is a bongo, with no envelope patched. After what a Buchla 292 is commonly said
//! to do; none was measured.
//!
//! ```
//! use synth_lpg::{Lpg, Mode};
//! # let tone = 0.5;
//! let mut gate = Lpg::new(96_000.0);
//! for n in 0..96_000 {
//!     let ping = if n < 96 { 1.0 } else { 0.0 }; // 1 ms of light
//!     let _heard = gate.run(tone, ping, Mode::Both);
//! }
//! ```
//!
//! - **Three modes,** what the cell closes: [`Mode::LowPass`] the top, and then the rest; [`Mode::Vca`] all of
//!   it alike; [`Mode::Both`] the two at once, which is the struck one.
//! - **The light** is the control signal, 0 to 1. The cell reaches 90 parts in 100 of it in 5 ms, so a ping
//!   shorter than that is a softer, darker one: 1 ms gets it to 0.37.
//! - **The fade is uneven:** four times as fast at full as when it's nearly dark, by one law from end to end
//!   (what a photocell's charge does: some of it goes by itself, some only by meeting more). And it's slower
//!   the longer the cell was lit: from full to a thousandth in 250 ms if it had rested, toward 500 the longer
//!   it's lit (471 after a second), and pings close together lengthen each other.
//! - **The cutoff goes as the level does,** 20 Hz dark to 20 kHz full, so it comes down the octaves steadily as
//!   the cell fades; the gain is the level to the power 1.5. Dark is silence, to the bit, in every mode.
//! - **A held light is a level held,** and one that moves is followed, quickly up and slowly down, even at a
//!   pitch that's heard. At 1, [`Mode::Vca`] is the input itself.
//! - A change of [`Mode`] is at once, and can click if it's made while something sounds: who switches it
//!   live fades across.
//! - [`stage::Gate`] is this as an effect in a chain, its light held by a setting.
//! - Nothing is late. Linear, but for its level: the light bends nothing in the sound.
//!
//! **A 1 ms ping, from the light going out** (measured 2026-12-22, at 96 kHz, as everything here):
//!
//! | after | 0 ms | 10 | 25 | 50 | 100 | 150 | 200 | 300 |
//! |---|---|---|---|---|---|---|---|---|
//! | the cell, dB | −8.7 | −12.3 | −16.8 | −23.0 | −33.7 | −43.6 | −53.3 | −72.4 |
//!
//! **How long the sound takes to fall 60 dB** from its loudest, ms after the light goes out:
//!
//! | lit for | the cell | 200 Hz: low-pass | vca | both | 1 kHz: low-pass | vca | both |
//! |---|---|---|---|---|---|---|---|
//! | 1 ms | 280 | 345 | 175 | 152 | 246 | 176 | 112 |
//! | 5 ms | 259 | 366 | 157 | 150 | 265 | 155 | 112 |
//! | 100 ms | 340 | 486 | 206 | 198 | 355 | 203 | 149 |
//! | 1 s | 471 | 664 | 286 | 275 | 490 | 284 | 210 |
//!
//! The brief had 100 ms for a rested cell, and the cutoff going by octaves as the level goes evenly. Those put
//! the cutoff near the bottom before the cell was half dark: a 5 ms ping on 200 Hz through both was gone in 26 ms,
//! a tick. So the cutoff goes as the level, and the rested time is 250.
//!
//! Its transcendentals are `libm`'s or plain arithmetic, so it gives the same bits on every machine, at any
//! block size. Nothing allocates, so it may run on JACK's thread.
//!
//! Written here, not moved.

pub mod stage;
#[cfg(test)]
mod tests;
pub mod vactrol;

use dsp_control::{Control, Kind, Scale, Unit};
use dsp_svf::{Coef, Svf};
use synth_ladder::coef;

pub use vactrol::Vactrol;

/// The low-pass's cutoff at a level of 0 and of 1, Hz, a straight line between. Starting figures.
pub const SHUT_HZ: f64 = 20.0;
pub const OPEN_HZ: f64 = 20_000.0;
/// The gain is the level to this power. A starting figure.
pub const RESPONSE: f64 = 1.5;
/// The low-pass's damping, `1/q`: flat to its cutoff, and no peak.
const DAMPING: f64 = std::f64::consts::SQRT_2;
/// Under this level [`Mode::LowPass`] turns down too, evenly, to nothing at 0: its cutoff alone, stopped at
/// [`SHUT_HZ`], would let the lows leak for ever.
const LEAK: f64 = 0.001;

/// What the cell closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// The top first and then the rest: a low-pass, coming down.
    LowPass,
    /// All of it alike: a gain.
    Vca,
    /// The two together.
    #[default]
    Both,
}

/// The low-pass at a level.
#[inline]
fn cutoff(level: f64, rate: f64) -> Coef {
    Coef::new(coef(SHUT_HZ + (OPEN_HZ - SHUT_HZ) * level, rate, 0.0), DAMPING)
}

/// One sample out by each mode.
struct Ways {
    low: f64,
    vca: f64,
    both: f64,
}

impl Ways {
    #[inline]
    fn by(&self, mode: Mode) -> f64 {
        match mode {
            Mode::LowPass => self.low,
            Mode::Vca => self.vca,
            Mode::Both => self.both,
        }
    }
}

/// A low-pass gate, one channel's.
#[derive(Clone, Copy, Debug)]
pub struct Lpg {
    /// The light and its cell, whose times off may be moved.
    pub cell: Vactrol,
    /// The gain is the level to this power, over 0.
    pub response: f64,
    rate: f64,
    svf: Svf,
    /// The level and the response that `coef` and `gain` were worked out for.
    at: (f64, f64),
    coef: Coef,
    gain: f64,
}

impl Lpg {
    /// Shut and at rest, to run at `rate` samples a second.
    pub fn new(rate: f64) -> Lpg {
        Lpg {
            cell: Vactrol::new(rate),
            response: RESPONSE,
            rate,
            svf: Svf::new(),
            at: (0.0, RESPONSE),
            coef: cutoff(0.0, rate),
            gain: 0.0,
        }
    }

    /// One sample through, `cv` the light, 0 to 1. A sample that isn't a finite number is as if it were 0.
    #[inline]
    pub fn run(&mut self, x: f64, cv: f64, mode: Mode) -> f64 {
        self.ways(x, cv).by(mode)
    }

    /// [`Lpg::run`] by every mode at once. The filter runs whichever is heard, so a change of mode finds it
    /// where the sound is.
    #[inline]
    fn ways(&mut self, x: f64, cv: f64) -> Ways {
        let level = self.cell.next(cv);
        if self.at != (level, self.response) {
            self.at = (level, self.response);
            self.coef = cutoff(level, self.rate);
            self.gain = libm::pow(level, self.response);
        }
        let x = if x.is_finite() { x } else { 0.0 };
        let low = self.svf.run(&self.coef, x).lp;
        Ways { low: low * (level / LEAK).min(1.0), vca: x * self.gain, both: low * self.gain }
    }
}

const MODES: &[&str] = &["low-pass", "vca", "both"];

const CONTROLS: &[Control] = &[
    Control {
        id: "mode",
        short: "MODE",
        long: "What closes as the light fades: low-pass, the top goes first and the sound gets darker and \
               then goes; vca, all of it fades alike and keeps its tone; both, darker and quieter together, \
               the way a struck thing dies away, for bongos and plucks",
        kind: Kind::Switch { positions: MODES, ratios: false },
        default: 2.0,
        detent: 2.0,
    },
    synth_env::slope::time(
        "off.short",
        "OFF SHORT",
        "How long it takes to fade after a quick ping, as a time (`150 ms`): short is a tap on wood, long \
         rings on",
        vactrol::SHORT,
    ),
    synth_env::slope::time(
        "off.long",
        "OFF LONG",
        "How long it takes to fade once it has been held open for half a second or more, as a time \
         (`500 ms`); in between, it's in between. Pings that come fast lengthen each other toward this",
        vactrol::LONG,
    ),
    Control {
        id: "response",
        short: "RESPONSE",
        long: "How the loudness follows the light, in vca and both: 1 is evenly; more drops away faster and \
               is tighter; less hangs on and then closes",
        kind: Kind::Value {
            lo: 0.5,
            hi: 4.0,
            scale: Scale::Linear,
            fine: 0.05,
            coarse: 0.5,
            unit: Unit::Plain,
        },
        default: RESPONSE,
        detent: RESPONSE,
    },
];

/// A low-pass gate's controls, the mode's positions in the order of [`Mode`]'s, a time's value in octaves of
/// a second, as [`Vactrol::short`] has it. Their ranges are starting figures.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
