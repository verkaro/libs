//! A four-pole ladder filter (2026-12-14, for mogi): four one-pole stages in a loop, each
//! stage's current the difference of the tanh of what goes in and of what it holds, as a
//! transistor ladder's is (Huovilainen, DAFx 2004), and discretized by the trapezoidal,
//! topology-preserving transform with no delay in the loop (Zavalishin, *The Art of VA Filter
//! Design*, sections 3.9, 5.3 and 6). The loop's equation is solved by two Newton steps a sample
//! from the last sample's answer (one until 2026-12-23, which could catch on a tone: `STEPS`).
//!
//! - **The cutoff is where it says:** prewarped, so each stage turns by exactly 45° there, and
//!   the loop oscillates there once the feedback reaches [`SELF_OSCILLATES`].
//! - **The bass thins** as the feedback rises (a level held comes out `1 / (1 + k)`), as the
//!   hardware's does. Nothing makes it up.
//! - **It starts from nothing only if something starts it:** silence in and nothing held gives
//!   silence out at any feedback. A player wanting self-oscillation feeds it a whisper.
//!
//! The input is in the stage's own units: ±1 is well into the curve. Scaling what's mixed into
//! it is the player's choice of drive. Plain arithmetic, the same bits on every machine at any
//! block size; nothing allocates, so it may run on JACK's thread. Run it at twice the rate
//! heard, or more.
//!
//! **What folds back at twice 48 kHz** grows with the drive and the pitch, as any saturator's
//! does: below 10 kHz, against a saw's fundamental, with feedback 2 (measured 2026-12-14, again 2026-12-23):
//!
//! | saw | drive 0.1 | 0.3 | 0.8 | 1.5 |
//! |---|---|---|---|---|
//! | 110 Hz | −106 dB | −89 | −76 | −71 |
//! | 880 Hz | −75 | −67 | −56 | −52 |
//! | 4186 Hz | −63 | −56 | −44 | −37 |
//!
//! Four times the rate is 10 to 20 dB better, for twice the work: a player's choice, by ear.
//!
//! [`stage::Filter`] is this as an effect in a chain.
//!
//! Written here, not moved.

pub mod fast;
pub mod stage;
#[cfg(test)]
mod tests;

use std::f64::consts::PI;

/// The feedback at which the loop holds a tone of its own.
pub const SELF_OSCILLATES: f64 = 4.0;

/// The highest cutoff, a part of the rate it runs at.
pub const TOP: f64 = 0.3;

/// Newton's steps a sample. With one, the answer trails the loop's by enough, the cutoff high and
/// the sound loud, that it could catch on a loud tone that never ended, with feedback well under
/// [`SELF_OSCILLATES`] (2026-12-23).
const STEPS: usize = 2;

/// The stage's coefficient for a cutoff of `hz` at `rate`, held to 0 to [`TOP`] of it, with
/// the feedback `k` it'll run at: past [`SELF_OSCILLATES`] the cutoff is raised by what the
/// curves would lower the loop's own tone by, so it sounds where the cutoff says.
#[inline]
pub fn coef(hz: f64, rate: f64, k: f64) -> f64 {
    fast::tan(PI * (hz * tuning(k) / rate).clamp(0.0, TOP))
}

/// What the cutoff is multiplied by. The stages' tanh makes each a little slower the louder
/// the loop's tone, and the loudness hangs on `k` alone, so the flattening does too: measured
/// (55 Hz to 1760 Hz at 96 kHz) as `x (432 − 405 x)` cents, where `x = (k − 4) / k`.
#[inline]
fn tuning(k: f64) -> f64 {
    if k <= SELF_OSCILLATES {
        return 1.0;
    }
    let x = (k - SELF_OSCILLATES) / k;
    let t = x * (432.0 - 405.0 * x) * std::f64::consts::LN_2 / 1200.0;
    1.0 + t * (1.0 + t * (0.5 + t / 6.0))
}

/// The filter's memory.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ladder {
    /// Each stage's integrator.
    s: [f64; 4],
    /// The last sample's answer, where the next one's search starts.
    y: [f64; 4],
    linear: bool,
}

impl Ladder {
    pub fn new() -> Ladder {
        Ladder::default()
    }

    /// With its tanh curves taken out, for measuring: a plain linear ladder.
    pub fn linear() -> Ladder {
        Ladder { linear: true, ..Ladder::default() }
    }

    pub fn reset(&mut self) {
        (self.s, self.y) = ([0.0; 4], [0.0; 4]);
    }

    /// The curve and its slope.
    #[inline]
    fn curve(&self, v: f64) -> (f64, f64) {
        if self.linear {
            (v, 1.0)
        } else {
            let t = fast::tanh(v);
            (t, 1.0 - t * t)
        }
    }

    /// One sample through: `x` in, `g` from [`coef`], `k` the feedback (0 for none). The fourth
    /// stage out.
    #[inline]
    pub fn run(&mut self, x: f64, g: f64, k: f64) -> f64 {
        let [s1, s2, s3, s4] = self.s;
        let mut y = self.y;
        for _ in 0..STEPS {
            let [y1, y2, y3, y4] = y;
            let (tu, du) = self.curve(x - k * y4);
            let (t1, d1) = self.curve(y1);
            let (t2, d2) = self.curve(y2);
            let (t3, d3) = self.curve(y3);
            let (t4, d4) = self.curve(y4);
            // How far each stage's equation is out.
            let f1 = y1 - s1 - g * (tu - t1);
            let f2 = y2 - s2 - g * (t1 - t2);
            let f3 = y3 - s3 - g * (t2 - t3);
            let f4 = y4 - s4 - g * (t3 - t4);
            // Newton's step. Each stage's correction is a + b·(the fourth's), since only the first
            // sees the fourth; and b is never above 0, so 1 − b can't vanish.
            let r1 = 1.0 / (1.0 + g * d1);
            let (a1, b1) = (-f1 * r1, -g * k * du * r1);
            let r2 = 1.0 / (1.0 + g * d2);
            let (a2, b2) = ((g * d1 * a1 - f2) * r2, g * d1 * b1 * r2);
            let r3 = 1.0 / (1.0 + g * d3);
            let (a3, b3) = ((g * d2 * a2 - f3) * r3, g * d2 * b2 * r3);
            let r4 = 1.0 / (1.0 + g * d4);
            let (a4, b4) = ((g * d3 * a3 - f4) * r4, g * d3 * b3 * r4);
            let e4 = a4 / (1.0 - b4);
            y = [y1 + a1 + b1 * e4, y2 + a2 + b2 * e4, y3 + a3 + b3 * e4, y4 + e4];
        }
        for i in 0..4 {
            self.y[i] = flush(y[i]);
            self.s[i] = flush(2.0 * y[i] - self.s[i]);
        }
        self.y[3]
    }
}

/// What's too small to hear is nothing, so a decay never reaches the slow, denormal numbers.
#[inline]
fn flush(v: f64) -> f64 {
    if v.abs() < 1e-30 { 0.0 } else { v }
}
