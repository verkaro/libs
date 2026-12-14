//! Divide-down (2026-12-14, for solana, the string ensemble synth): one top note's master and
//! the octaves below it, each the master halved again, as an organ's flip-flops halve it. So a
//! note's octaves are locked to one another and never beat.
//!
//! A [`Divider`] counts its master's whole cycles as well as the fraction it's in, since a
//! phase wrapped to one cycle can't be halved. It gives a band-limited square for each octave,
//! and [`saws`] makes a saw of each octave from the squares at and above it.

use crate::{MAX_STEP, blep, frac};

/// The most octaves a divider gives, the master's own among them.
pub const OCTAVES: usize = 16;

/// One master and where it is: the whole cycles gone by, and the part of this one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Divider {
    whole: u64,
    phase: f64,
}

impl Divider {
    /// `cycles` of the master from the start (0 or more): the fraction is where the master is,
    /// and the whole part where each octave below it is in its own longer cycle.
    pub fn new(cycles: f64) -> Divider {
        let c = if cycles.is_finite() { cycles.max(0.0) } else { 0.0 };
        Divider { whole: c.floor() as u64, phase: c - c.floor() }
    }

    /// The sample where it is, then on by `step` of a master cycle (the top note's frequency
    /// over the sample rate, held to 0 to [`MAX_STEP`]). `squares[k]` is the square `k` octaves
    /// below the master, `squares[0]` its own, up to [`OCTAVES`] of them. Every square rises as
    /// its cycle starts and falls half way.
    #[inline]
    pub fn next(&mut self, step: f64, squares: &mut [f64]) {
        let dt = step.clamp(0.0, MAX_STEP);
        let mut part = 1.0;
        for (k, out) in squares.iter_mut().take(OCTAVES).enumerate() {
            // This octave's place: the master's cycles since its own cycle began.
            let p = ((self.whole & ((1 << k) - 1)) as f64 + self.phase) * part;
            let dt = dt * part;
            let naive = if p < 0.5 { 1.0 } else { -1.0 };
            *out = naive + blep(p, dt) - blep(frac(p + 0.5), dt);
            part *= 0.5;
        }
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
            self.whole = self.whole.wrapping_add(1);
        }
    }
}

/// A saw for each octave of `squares` (the master's first, as [`Divider::next`] gives them):
/// half its own square and half the saw an octave up, so each is its square and those above it,
/// each at half the one below. All have a unit saw's fundamental, and its harmonics up to the
/// first that only a square above the master would give: the master's own is a square at half
/// level, an octave down lacks every fourth harmonic, two every eighth, and so on. They fall.
#[inline]
pub fn saws(squares: &[f64], saws: &mut [f64]) {
    let mut above = 0.0;
    for (saw, square) in saws.iter_mut().zip(squares) {
        above = 0.5 * (square + above);
        *saw = above;
    }
}
