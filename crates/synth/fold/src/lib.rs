//! A wavefolder (2026-12-22, for lunchbox, a modular synth on the command line; the family's
//! `BRIEF-lunchbox-libs.md`, step S8): a sound pushed past a limit turns
//! back on itself rather than clipping, and past the next turns again, so a sine becomes a bright, hollow
//! tone that opens and shuts with its gain. The West Coast way to a tone: something plain, made richer,
//! where a ladder makes something rich plainer.
//!
//! ```
//! use synth_fold::{Curve, Fold};
//! # let (x, envelope) = (0.5, 0.3);
//! let mut fold = Fold::new(Curve::Sine);
//! let heard = fold.run(x, 1.0 + 6.0 * envelope, 0.0);
//! ```
//!
//! - **Where it folds.** The sound goes in at `gain · x + bias`. [`Curve::Tri`] passes that straight up to
//!   1, turns at a corner there, and turns again at 3, 5 and so on; [`Curve::Sine`] is its sine, which
//!   turns at π/2, 3π/2 and so on, rounded. Both reach 1 and no further, but for the bias.
//! - **The gain and the bias may move every sample,** at audio rate too, and so may go anywhere, either side
//!   of 0. How they moved between two samples is averaged with the sound.
//! - **A bias alone is silence,** exactly, still or moving: what the curve makes of it is taken off, the
//!   same way it was made. So the sound can reach 2 with one. **A biased fold of a sound has DC,** which is
//!   the wave's own (−0.66, a full sine by 3 with a bias of 0.5, triangle); a high-pass after it takes it out.
//! - **Half a sample late** ([`Fold::LATENCY`]). Each sample is the curve's average over the way from the one
//!   before (`dsp_drive::curve::average`, first-order antiderivative anti-aliasing), so there's a sample's
//!   smoothing in it: short of the first fold, what comes out is the mean of the last two samples in. At
//!   twice 48 kHz that's 0.005 dB down at 1 kHz, 0.12 at 5, 0.47 at 10 and 2.0 at 20.
//!
//! **What folds back below 20 kHz,** at twice 48 kHz, a full sine in, the worst there is with the gain
//! anywhere from 1 to 10, against the loudest harmonic, since a fold can take out its own fundamental
//! (measured 2026-12-22, by what assay's `aliasing` reads):
//!
//! | sine in | triangle | not averaged | sine | not averaged |
//! |---|---|---|---|---|
//! | 245 Hz | −67 dB | −55 dB | under −200 dB | under −200 dB |
//! | 995 Hz | −44 | −32 | under −200 | under −200 |
//! | 3995 Hz | −35 | −20 | −118 | −100 |
//!
//! So a triangle's corners cost it, high up and pushed hard: for a clean tone up there, the sine. That one's
//! harmonics stop by themselves soon after the gain's own number of them, which is why there's so little to
//! fold back.
//!
//! [`stage::Folder`] is this as an effect in a chain.
//!
//! Its transcendentals are `libm`'s, so it gives the same bits on every machine, at any block size.
//! Nothing allocates, so it may run on JACK's thread.
//!
//! Written here, not moved.

pub mod stage;
#[cfg(test)]
mod tests;

use dsp_control::{Control, Kind, Scale, Unit};
use dsp_drive::curve::{self, average};

/// The way it folds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Curve {
    /// Straight, with a corner where it turns: at 1, 3, 5 and so on, either side of 0.
    Tri,
    /// Round: it turns at π/2, 3π/2, 5π/2 and so on, either side of 0.
    Sine,
}

impl Curve {
    #[inline]
    fn at(self, u: f64) -> f64 {
        match self {
            Curve::Tri => curve::fold(1.0, u),
            Curve::Sine => curve::sine_fold(1.0, u),
        }
    }

    #[inline]
    fn anti(self, u: f64) -> f64 {
        match self {
            Curve::Tri => curve::fold_anti(1.0, u),
            Curve::Sine => curve::sine_fold_anti(1.0, u),
        }
    }
}

/// A place on the curve that moves a sample at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Place {
    last: f64,
    /// The antiderivative there, if it's been worked out: only for speed.
    known: Option<f64>,
}

impl Place {
    /// The curve's average on the way to `u`.
    #[inline]
    fn to(&mut self, curve: Curve, u: f64) -> f64 {
        let (v, known) = average(|x| curve.at(x), |x| curve.anti(x), self.last, self.known, u);
        *self = Place { last: u, known };
        v
    }
}

/// A wavefolder, one channel's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fold {
    curve: Curve,
    /// Where the sound is on the curve, and where its bias alone would be.
    sound: Place,
    rest: Place,
}

impl Fold {
    /// How late the sound comes out, samples.
    pub const LATENCY: f64 = 0.5;

    /// By `curve`, as if there had been silence, and no bias.
    pub fn new(curve: Curve) -> Fold {
        Fold { curve, sound: Place::default(), rest: Place::default() }
    }

    /// One sample through: the curve at `gain · x + bias`, less the curve at `bias`. At a value that
    /// isn't a finite number it stays where it was.
    #[inline]
    pub fn run(&mut self, x: f64, gain: f64, bias: f64) -> f64 {
        let (mut u, mut b) = (gain * x + bias, bias);
        if !u.is_finite() {
            (u, b) = (self.sound.last, self.rest.last);
        }
        self.sound.to(self.curve, u) - self.rest.to(self.curve, b)
    }
}

const CURVES: &[&str] = &["triangle", "sine"];

const CONTROLS: &[Control] = &[
    Control {
        id: "curve",
        short: "CURVE",
        long: "How the wave turns back when it goes too far: triangle, at a sharp corner, brighter and \
               edgier; sine, round, smoother and more hollow",
        kind: Kind::Switch { positions: CURVES, ratios: false },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "gain",
        short: "GAIN",
        long: "How far the wave is pushed into the fold: at 1 a full-level sound just reaches the first \
               one, and each 2 more folds it once more either side, so the tone opens and gets brighter. \
               Sweep it for the West Coast sound",
        kind: Kind::Value {
            lo: 0.0,
            hi: 10.0,
            scale: Scale::Linear,
            fine: 0.05,
            coarse: 0.5,
            unit: Unit::Plain,
        },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "bias",
        short: "BIAS",
        long: "Pushes the wave to one side, so one half folds before the other: 0 is even and hollow, odd \
               harmonics alone; either way from it brings in the even ones, fuller and more nasal",
        kind: Kind::Value {
            lo: -1.0,
            hi: 1.0,
            scale: Scale::Linear,
            fine: 0.01,
            coarse: 0.1,
            unit: Unit::Plain,
        },
        default: 0.0,
        detent: 0.0,
    },
];

/// A wavefolder's controls. Their ranges, and a gain of 1, are starting figures.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
