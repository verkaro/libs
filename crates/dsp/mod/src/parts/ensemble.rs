//! The ensemble (solana, 2026-12-14): three delays round 10 ms, each swept by a slow and a fast LFO, the
//! three a third of a cycle apart in both. The dry sound goes into one line (`dsp-delay`) read in three
//! places; none of it comes out but through them. It goes in with its treble rolled off, as a
//! bucket brigade's would be.
//!
//! The figures are solana's, set by Warren's ear (its `docs/decisions.md`).
//!
//! **What a sweep does to pitch.** A delay moving at `d` seconds a second shifts a pitch by the
//! ratio `1 − d`, so an LFO of `f` Hz and depth `a` seconds bends it by up to `2π f a`: at depth
//! 1 the slow sweep is 13 cents either way and the fast one 6.

use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};

use dsp_biquad::Biquad;
use dsp_control::Ramp;
use dsp_control::lfo::Counted;
use dsp_delay::Delay;

use super::flush;

/// The delay lines.
pub const LINES: usize = 3;
/// The delay all three sweep round, seconds.
pub const BASE_SECS: f64 = 0.010;
/// The slow LFO, and how far it sweeps either way at depth 1.
pub const SLOW_HZ: f64 = 0.6;
pub const SLOW_SECS: f64 = 0.002;
/// The fast one. Not a whole number of times the slow, so the two don't fall into step and make
/// a beat of it.
pub const FAST_HZ: f64 = 5.63;
pub const FAST_SECS: f64 = 0.000_1;
/// Above this what goes into the line falls away, 12 dB an octave.
pub const DARK_HZ: f64 = 6_000.0;
/// The deepest: the lines then run from 5.8 to 14.2 ms.
pub const MAX_DEPTH: f64 = 2.0;

/// Each line's place, left then right: the first leans left, the second is in the middle, the
/// third leans right, each with the same power in all.
pub(super) const PAN: [(f64, f64); LINES] =
    [(0.972_370, 0.233_445), (FRAC_1_SQRT_2, FRAC_1_SQRT_2), (0.233_445, 0.972_370)];
/// The lines' sum back to the dry sound's level.
pub(super) const WET: f64 = 0.8;

/// The low-pass on the way in.
pub(crate) fn dark(rate: f64) -> Biquad {
    Biquad::lowpass(DARK_HZ, FRAC_1_SQRT_2, rate)
}

/// The three swept lines, alone: the body, handed its LFOs' places.
pub(crate) struct Lines {
    line: Delay,
    dark: Biquad,
    state: [f64; 4],
    /// The base, in samples.
    base: f64,
    /// Held to 0 to [`MAX_DEPTH`] by whoever sets it. Slow, since it bends the pitch while it moves.
    pub depth: Ramp,
    rate: f64,
    /// Each line's delay at the last sample, samples: the bucket brigades sweep by them too.
    pub delays: [f64; LINES],
}

impl Lines {
    pub fn new(rate: f64, depth: f64) -> Lines {
        let longest = (BASE_SECS + MAX_DEPTH * (SLOW_SECS + FAST_SECS)) * rate;
        Lines {
            line: Delay::new(longest.ceil() as usize + 1),
            dark: dark(rate),
            state: [0.0; 4],
            base: BASE_SECS * rate,
            depth: Ramp::new(depth, (crate::DELAY_SECS * rate).round() as usize),
            rate,
            delays: [BASE_SECS * rate; LINES],
        }
    }

    /// The next dry sample in, and what each line gives, the LFOs at `slow` and `fast` of their cycles.
    #[inline]
    pub fn taps(&mut self, dry: f64, slow: f64, fast: f64) -> [f64; LINES] {
        let mut x = [dry];
        self.dark.process(&mut x, &mut self.state);
        flush(&mut self.state);
        self.line.write(x[0]);
        let slow = thirds(slow);
        let fast = thirds(fast);
        let depth = self.depth.advance();
        let slow_depth = depth * SLOW_SECS * self.rate;
        let fast_depth = depth * FAST_SECS * self.rate;
        self.delays = std::array::from_fn(|k| self.base + slow_depth * slow[k] + fast_depth * fast[k]);
        self.delays.map(|delay| self.line.read(delay))
    }
}

/// The lines in their places, left and right.
#[inline]
pub(crate) fn sides(taps: [f64; LINES]) -> (f64, f64) {
    let side = |gain: fn((f64, f64)) -> f64| {
        WET * PAN.iter().zip(taps).fold(0.0, |sum, (pan, tap)| sum + gain(*pan) * tap)
    };
    (side(|p| p.0), side(|p| p.1))
}

/// The ensemble.
pub struct Ensemble {
    lines: Lines,
    slow: Counted,
    fast: Counted,
}

impl Ensemble {
    /// The lines at `rate` samples a second, swept `depth` (0 to [`MAX_DEPTH`]), the LFOs
    /// starting at `slow` and `fast` of a cycle.
    pub fn new(rate: f64, depth: f64, slow: f64, fast: f64) -> Ensemble {
        Ensemble {
            lines: Lines::new(rate, depth.clamp(0.0, MAX_DEPTH)),
            slow: Counted::new(SLOW_HZ, slow, rate),
            fast: Counted::new(FAST_HZ, fast, rate),
        }
    }

    /// A new depth, held to 0 to [`MAX_DEPTH`], reached by degrees.
    pub fn set_depth(&mut self, depth: f64) {
        self.lines.depth.retarget(depth.clamp(0.0, MAX_DEPTH));
    }

    /// The next dry sample in, and what each line gives.
    #[inline]
    pub fn taps(&mut self, dry: f64) -> [f64; LINES] {
        let (slow, fast) = (self.slow.advance(), self.fast.advance());
        self.lines.taps(dry, slow, fast)
    }

    /// Where the three lines stood at the last sample, samples.
    pub fn delays(&self) -> [f64; LINES] {
        self.lines.delays
    }

    /// The next dry sample in, and left and right out.
    #[inline]
    pub fn next(&mut self, dry: f64) -> (f64, f64) {
        sides(self.taps(dry))
    }

    /// [`Ensemble::next`] with its LFOs at `slow` and `fast` of their cycles, and its own left as they were.
    #[inline]
    pub fn next_at(&mut self, dry: f64, slow: f64, fast: f64) -> (f64, f64) {
        sides(self.lines.taps(dry, slow, fast))
    }
}

/// The sine at `place` of a cycle, and a third and two thirds of a cycle on.
#[inline]
fn thirds(place: f64) -> [f64; LINES] {
    let (s, c) = libm::sincos(TAU * place);
    let (turn_c, turn_s) = (-0.5, libm::sin(2.0 * PI / 3.0));
    [s, s * turn_c + c * turn_s, s * turn_c - c * turn_s]
}
