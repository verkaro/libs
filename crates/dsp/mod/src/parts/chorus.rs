//! A chorus after an instrument (solana, 2026-12-14): each side is heard as it came in, with a copy of
//! itself beside it, swept slowly and a little duller, the two sides' sweeps opposed.
//!
//! Warren's idea, on hearing solana's ensemble as harsh. The figures are solana's.

use std::f64::consts::{FRAC_1_SQRT_2, TAU};

use dsp_biquad::Biquad;
use dsp_control::lfo::Counted;
use dsp_control::{FADE_S, Fade, samples};
use dsp_delay::Delay;

use super::flush;
use crate::blend::fade;

/// The delay the copy sweeps round, seconds.
pub const BASE_SECS: f64 = 0.015;
/// How far it sweeps either way, seconds: about 15 cents at its fastest.
pub const SWEEP_SECS: f64 = 0.003;
/// Its rate: no simple part of either of the ensemble's.
pub const HZ: f64 = 0.47;
/// Above this the copy falls away, as a bucket-brigade's would.
pub const DARK_HZ: f64 = 7_000.0;
/// The sound and its copy, each: the same power as the sound alone where they don't line up.
const MIX: f64 = FRAC_1_SQRT_2;

/// A low-pass for each side, whose corner crossfades to a new one.
pub(crate) struct Dark {
    rate: f64,
    pub corner: Fade<f64>,
    /// The filter faded to, its corner, and each side's memory; and the one faded from.
    hz: f64,
    now: (Biquad, [[f64; 4]; 2]),
    was: (Biquad, [[f64; 4]; 2]),
}

impl Dark {
    fn new(hz: f64, rate: f64) -> Dark {
        let at = (Dark::filter(hz, rate), [[0.0; 4]; 2]);
        Dark { rate, corner: Fade::new(hz, samples(FADE_S, rate)), hz, now: at, was: at }
    }

    pub fn filter(hz: f64, rate: f64) -> Biquad {
        Biquad::lowpass(hz, FRAC_1_SQRT_2, rate)
    }

    #[inline]
    fn next<const C: usize>(&mut self, x: [f64; C]) -> [f64; C] {
        let (_, to, t) = self.corner.advance();
        if to != self.hz {
            // It goes on from what the old one remembers, so it's there well before it's heard.
            self.was = self.now;
            (self.hz, self.now.0) = (to, Dark::filter(to, self.rate));
        }
        let one = |(filter, states): &mut (Biquad, [[f64; 4]; 2]), c: usize| {
            let mut y = [x[c]];
            filter.process(&mut y, &mut states[c]);
            flush(&mut states[c]);
            y[0]
        };
        std::array::from_fn(|c| {
            let new = one(&mut self.now, c);
            if t == 1.0 { new } else { fade(one(&mut self.was, c), new, t) }
        })
    }
}

/// The two copies, alone: the body, handed its LFO's place.
pub(crate) struct Copies {
    lines: [Delay; 2],
    pub dark: Dark,
    /// Each side's delay at the last sample, samples.
    pub delays: [f64; 2],
}

impl Copies {
    /// Lines of up to `longest` samples, darkened from `dark_hz`.
    pub fn new(longest: f64, dark_hz: f64, rate: f64) -> Copies {
        let longest = longest.ceil() as usize + 1;
        Copies {
            lines: std::array::from_fn(|_| Delay::new(longest)),
            dark: Dark::new(dark_hz, rate),
            delays: [0.0; 2],
        }
    }

    /// The next sample of each side in, and its copy out: `sweep` either way of `base`, samples, the
    /// LFO at `place` of its cycle. One alone is the left.
    #[inline]
    pub fn next<const C: usize>(&mut self, x: [f64; C], place: f64, base: f64, sweep: f64) -> [f64; C] {
        let swing = sweep * libm::sin(TAU * place);
        self.delays = [base + swing, base - swing];
        let dulled = self.dark.next(x);
        std::array::from_fn(|c| {
            self.lines[c].write(dulled[c]);
            self.lines[c].read(self.delays[c])
        })
    }
}

/// The chorus.
pub struct Chorus {
    copies: Copies,
    lfo: Counted,
    /// In samples.
    base: f64,
    sweep: f64,
}

impl Chorus {
    /// A chorus at `rate` samples a second, its LFO starting at `place` of a cycle.
    pub fn new(rate: f64, place: f64) -> Chorus {
        Chorus {
            copies: Copies::new((BASE_SECS + SWEEP_SECS) * rate, DARK_HZ, rate),
            lfo: Counted::new(HZ, place, rate),
            base: BASE_SECS * rate,
            sweep: SWEEP_SECS * rate,
        }
    }

    /// The next sample of each side in, and each with its copy out.
    #[inline]
    pub fn next(&mut self, left: f64, right: f64) -> (f64, f64) {
        let place = self.lfo.advance();
        self.next_at(left, right, place)
    }

    /// [`Chorus::next`] with its LFO at `place` of its cycle, and its own left as it was.
    #[inline]
    pub fn next_at(&mut self, left: f64, right: f64, place: f64) -> (f64, f64) {
        let [l, r] = self.copies.next([left, right], place, self.base, self.sweep);
        (MIX * (left + l), MIX * (right + r))
    }
}
