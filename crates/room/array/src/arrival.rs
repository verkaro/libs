//! A looped sweep from a speaker, and from it when each mic first hears it, and how loud that first
//! arrival is with the room left out: what a distance is read from, and a figure-8 is aimed by. Its null
//! fills with the room's sound, so a plain level hardly shows it.
//!
//! The speaker and the interface are late by some unknown time, the same for every mic. So times are
//! taken against the anchor's, and distances from its own, which is measured by hand.

use crate::align::summit;
use crate::{Complex, db};
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use room_sweep::Inverse;
use std::sync::Arc;

/// The speed of sound, m/s, at 20 °C. A degree is 0.2% of it: 2 mm in a metre.
pub const SOUND: f64 = 343.0;

/// What's under this is left out, Hz: a small speaker has little there, and close to it a figure-8 has
/// too much.
pub const ABOVE: f64 = 500.0;

/// How long either side of its middle a first arrival is listened to, s.
const AROUND: f64 = 0.001;

/// After the anchor's, how long a mic's is looked for, s: 3.4 m further.
const WITHIN: f64 = 0.010;

/// A first arrival.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Arrival {
    /// When, in samples round the loop.
    pub at: f64,
    /// How loud, dB, from [`ABOVE`] up: 0 is the loop as it was played.
    pub level: f64,
    pub inverted: bool,
}

/// The loop, made ready to listen for.
pub struct Loop {
    inverse: Inverse,
    n: usize,
    rate: f64,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
}

/// What a mic makes of the loop: its response, round and round, from [`ABOVE`] up.
pub struct Heard {
    ir: Vec<f64>,
    rate: f64,
}

impl Loop {
    /// `played` is the loop once round, a sweep from [`room_sweep::Sweep`] say, its gap with it. It wants
    /// to be longer than the room rings.
    pub fn new(played: &[f64], rate: f64) -> Loop {
        let mut p = RealFftPlanner::<f64>::new();
        let n = played.len();
        let inverse = Inverse::new(played, n, rate, &mut p);
        Loop { inverse, n, rate, fwd: p.plan_fft_forward(n), inv: p.plan_fft_inverse(n) }
    }

    /// Once round, in samples.
    pub fn round(&self) -> usize {
        self.n
    }

    /// What a mic recorded while the loop was going, as many whole rounds of it as there are, averaged;
    /// what's over is left. It can begin anywhere in the loop, so long as every mic's begins together.
    /// None for less than a round.
    pub fn hear(&self, recorded: &[f64]) -> Option<Heard> {
        let rounds = recorded.len() / self.n;
        if rounds == 0 {
            return None;
        }
        let mut x = vec![0.0; self.n];
        for round in recorded.chunks_exact(self.n) {
            x.iter_mut().zip(round).for_each(|(x, r)| *x += r / rounds as f64);
        }
        let mut x = self.inverse.run(&x);
        let mut f: Vec<Complex<f64>> = self.fwd.make_output_vec();
        self.fwd.process(&mut x, &mut f).ok()?;
        for (k, f) in f.iter_mut().enumerate() {
            // Up over an octave or so about it, in step with what was there.
            let u = (k as f64 * self.rate / self.n as f64 / ABOVE - 0.5).clamp(0.0, 1.0);
            *f *= (0.5 - 0.5 * libm::cos(std::f64::consts::PI * u)) / self.n as f64;
        }
        self.inv.process(&mut f, &mut x).ok()?;
        Some(Heard { ir: x, rate: self.rate })
    }
}

impl Heard {
    fn get(&self, k: isize) -> f64 {
        self.ir[k.rem_euclid(self.ir.len() as isize) as usize]
    }

    /// The anchor's: the loudest there is, since it's the closest. None if it heard nothing.
    pub fn anchor(&self) -> Option<Arrival> {
        let k = (0..self.ir.len()).max_by(|a, b| self.ir[*a].abs().total_cmp(&self.ir[*b].abs()))?;
        self.at(k as isize)
    }

    /// Any other mic's, the anchor's having come at `anchor`: the first peak that's half as high as the
    /// highest there, up to 3.4 m further away. None if there's none. A mic in its null gives a reflection's
    /// instead: see [`Heard::level`].
    pub fn first(&self, anchor: f64) -> Option<Arrival> {
        let from = (anchor - AROUND * self.rate).floor() as isize;
        let to = (anchor + WITHIN * self.rate).ceil() as isize;
        let high = (from..=to).map(|k| self.get(k).abs()).fold(0.0, f64::max);
        let peak = |k: &isize| {
            let v = self.get(*k).abs();
            v >= 0.5 * high && v >= self.get(k - 1).abs() && v >= self.get(k + 1).abs()
        };
        self.at((from..=to).find(peak)?)
    }

    fn at(&self, k: isize) -> Option<Arrival> {
        let v = self.get(k);
        if v == 0.0 || !v.is_finite() {
            return None;
        }
        let at = k as f64 + summit(self.get(k - 1).abs(), v.abs(), self.get(k + 1).abs()).0;
        Some(Arrival { at, level: self.level(at), inverted: v < 0.0 })
    }

    /// How loud it is for a millisecond either side of `at`, dB. For a mic in its null, which has no
    /// arrival to find: `at` is then another's in the same place, as the omni's is the figure-8's.
    pub fn level(&self, at: f64) -> f64 {
        let half = AROUND * self.rate;
        let (from, to) = ((at - half).ceil() as isize, (at + half).floor() as isize);
        let power: f64 = (from..=to)
            .map(|k| {
                let w = 0.5 + 0.5 * libm::cos(std::f64::consts::PI * (k as f64 - at) / half);
                let v = w * self.get(k);
                v * v
            })
            .sum();
        db(power.max(1e-30))
    }

    /// How much of what `other` hears for a millisecond either side of `theirs` this one hears at `at`: a
    /// ratio of amplitudes, below 0 if it's upside down. None if the other hears nothing there. A figure-8
    /// is aimed by it against the omni beside it: it goes through nothing as the null passes the speaker, so
    /// its sign says which side the null is on, which [`Heard::level`] can't.
    pub fn along(&self, at: f64, other: &Heard, theirs: f64) -> Option<f64> {
        let half = AROUND * self.rate;
        let (from, to) = ((theirs - half).ceil() as isize, (theirs + half).floor() as isize);
        let shift = (at - theirs).round() as isize;
        let (mut both, mut alone) = (0.0, 0.0);
        for k in from..=to {
            let w = 0.5 + 0.5 * libm::cos(std::f64::consts::PI * (k as f64 - theirs) / half);
            let v = other.get(k);
            both += w * w * v * self.get(k + shift);
            alone += w * w * v * v;
        }
        (alone > 0.0).then_some(both / alone)
    }
}

/// How far a mic is, m, the anchor being `anchor_m` away: from when each hears the loop.
pub fn distance(anchor: &Arrival, anchor_m: f64, mic: &Arrival, rate: f64) -> f64 {
    anchor_m + (mic.at - anchor.at) / rate * SOUND
}
