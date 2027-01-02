//! The crossfade, and the lengths every unit ramps and fades by (`specs/shared.md`, "Ramps").
//! Moved here from `dsp-dynamics` 2026-12-19, when `dsp-drive` became its second user, as [`Ramp`]
//! was before it. No audio: a weight a sample.
//!
//! [`Ramp`]: crate::Ramp

/// A crossfade's length, and a ramp's, in seconds.
pub const FADE_S: f64 = 0.010;
pub const RAMP_S: f64 = 0.005;

/// `t · rate` in whole samples, as every ramp and fade counts.
pub fn samples(t: f64, rate: f64) -> usize {
    libm::round(t * rate) as usize
}

/// A crossfade's sample, `t` of the way from one to the other; there, that one to the bit.
#[inline]
pub fn fade(from: f64, to: f64, t: f64) -> f64 {
    if t == 1.0 { to } else { (1.0 - t) * from + t * to }
}

/// The 10 ms equal-gain crossfade (`specs/shared.md`, "Ramps"): between two states of a unit (In
/// and out, a mode, a voicing), `(1 − t)·from + t·to`, `t = k/N`. It runs to its end; a target
/// that comes meanwhile waits, the latest replacing any waiting, and starts the next fade when it
/// ends. A target set before the fade has run a sample replaces it, as if the first never came.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fade<T> {
    from: T,
    to: T,
    k: usize,
    n: usize,
    waiting: Option<T>,
}

impl<T: Copy + PartialEq> Fade<T> {
    /// Settled at `at`, fading over `n` samples (`samples(FADE_S, rate)`).
    pub fn new(at: T, n: usize) -> Fade<T> {
        Fade { from: at, to: at, k: n, n, waiting: None }
    }

    /// A new target, in force from the next sample.
    pub fn set(&mut self, v: T) {
        if self.k == self.n {
            if v != self.to {
                (self.from, self.to, self.k) = (self.to, v, 0);
            }
        } else if self.k == 0 {
            // Started but not yet run: replaced.
            if v == self.from {
                (self.to, self.k) = (v, self.n);
            } else {
                self.to = v;
            }
        } else {
            self.waiting = if v == self.to { None } else { Some(v) };
        }
    }

    /// Settled at `v` at once: nothing to fade from (a unit that has run nothing yet).
    pub fn jump(&mut self, v: T) {
        (self.from, self.to, self.k, self.waiting) = (v, v, self.n, None);
    }

    /// The next sample: what it fades from, to, and `t`, the weight of `to`. Settled, `t` is 1.0
    /// and `from` is `to`.
    #[inline]
    pub fn advance(&mut self) -> (T, T, f64) {
        if self.k == self.n
            && let Some(w) = self.waiting.take()
        {
            (self.from, self.to, self.k) = (self.to, w, 0);
        }
        if self.k < self.n {
            self.k += 1;
            if self.k == self.n {
                self.from = self.to;
                return (self.to, self.to, 1.0);
            }
            return (self.from, self.to, self.k as f64 / self.n as f64);
        }
        (self.to, self.to, 1.0)
    }

    /// The state in force once the fade ends: the latest target, waiting or running.
    pub fn target(&self) -> T {
        self.waiting.unwrap_or(self.to)
    }

    /// Whether no fade runs or waits.
    pub fn done(&self) -> bool {
        self.k == self.n && self.waiting.is_none()
    }

    /// Whether a fade is running: a unit needs `from`'s path only while it is.
    pub fn fading(&self) -> bool {
        self.k < self.n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_crossfade_lands_on_what_it_fades_to() {
        assert_eq!([fade(2.0, 4.0, 0.0), fade(2.0, 4.0, 0.25), fade(2.0, 4.0, 1.0)], [2.0, 2.5, 4.0]);
        // Whatever it came from.
        assert_eq!(fade(f64::INFINITY, -0.0, 1.0).to_bits(), (-0.0f64).to_bits());
    }
}
