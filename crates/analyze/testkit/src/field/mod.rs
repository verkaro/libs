//! Several mics in a room, every part known: for anything that listens with more than one. Written
//! for moldymike, 2026-12-19 (its `BRIEF-moldymike.md`, step 1), from the formulas and figures in
//! its `reference/` scripts (`array_reference.py`, `take_sim.py`, `hard_room.py`).
//!
//! - Here, the closed forms: first-order mics ([`Mic`]) in a field of sound from everywhere at
//!   once ([`covariance`]), and before a mouth close by ([`direct`]). Nothing is simulated.
//! - [`response`]: what a mic hears of a point in a shoebox room, its direct sound, its early
//!   reflections and what's left kept apart.
//! - [`room`]: the rooms. [`Setup::ideal`] is one a formula describes, [`Setup::hard`] one built to
//!   be unkind. Each gives takes and room tone as files ([`Room::take`], [`Room::tone`]) or as it
//!   runs ([`Live`]), and its mics can be moved while it does.
//!
//! **Axes.** Metres. In a room, x and y are the floor's and z is up, from a corner. Time goes as
//! `e^(jωt)`, so a later sound has a phase further behind.
//!
//! **What it leaves out:** a mouth's and a speaker's directivity, patterns that change with
//! frequency, furniture, walls that take more at one frequency than another, real speech.

mod conv;
pub mod response;
pub mod room;

#[cfg(test)]
mod tests;

pub use realfft::num_complex::Complex;
pub use response::{LEAD, Response};
pub use room::{Conditions, Heard, Kind, Live, Room, Setup, Take};

use std::f64::consts::TAU;

/// The speed of sound, m/s.
pub const SOUND: f64 = 343.0;

/// A place, or a direction, in metres.
pub type Point = [f64; 3];

pub(crate) fn dot(a: Point, b: Point) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn less(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn plus(a: Point, b: Point) -> Point {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn length(a: Point) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn unit(a: Point) -> Point {
    let r = length(a);
    [a[0] / r, a[1] / r, a[2] / r]
}

/// A first-order mic: it hears a sound `θ` off its aim at `p + (1 − p)·cos θ`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mic {
    pub at: Point,
    /// Where it points, one long.
    pub aim: Point,
    /// 1 is an omni, 0.5 a cardioid, 0 a figure-8.
    pub p: f64,
}

impl Mic {
    /// A mic at `at`, pointing along `aim` (any length but nothing).
    pub fn new(at: Point, aim: Point, p: f64) -> Mic {
        Mic { at, aim: unit(aim), p }
    }

    /// What it makes of a plane wave from the direction `from`, one long.
    pub fn plane(&self, from: Point) -> f64 {
        self.p + (1.0 - self.p) * dot(from, self.aim)
    }
}

/// The covariance of what `mics` hear of sound coming equally from everywhere at `hz`, an omni's
/// power being 1. Row by row: `[i·n + j]` is the mean of `xᵢ·x̄ⱼ`. Closed form.
pub fn covariance(mics: &[Mic], hz: f64) -> Vec<Complex<f64>> {
    let k = TAU * hz / SOUND;
    let mut r = Vec::with_capacity(mics.len() * mics.len());
    for a in mics {
        for b in mics {
            let d = less(a.at, b.at);
            let apart = length(d);
            let x = k * apart;
            // Spherical Bessel functions: j0, j1 over x, and j2.
            let (j0, j1x, j2) = if x < 0.05 {
                let x2 = x * x;
                (
                    1.0 - x2 / 6.0 + x2 * x2 / 120.0,
                    1.0 / 3.0 - x2 / 30.0 + x2 * x2 / 840.0,
                    x2 / 15.0 - x2 * x2 / 210.0,
                )
            } else {
                let j0 = libm::sin(x) / x;
                let j1x = (j0 - libm::cos(x)) / (x * x);
                (j0, j1x, 3.0 * j1x - j0)
            };
            let along = if apart > 0.0 { unit(d) } else { [0.0; 3] };
            let (qa, qb) = (1.0 - a.p, 1.0 - b.p);
            let (ca, cb) = (dot(a.aim, along), dot(b.aim, along));
            let re = a.p * b.p * j0 + qa * qb * (dot(a.aim, b.aim) * j1x - ca * cb * j2);
            let im = (a.p * qb * cb + b.p * qa * ca) * j1x * x;
            r.push(Complex::new(re, im));
        }
    }
    r
}

/// `r`, a covariance row by row, with each mic's own hiss added `margin_db` under its own share.
pub fn with_hiss(mut r: Vec<Complex<f64>>, margin_db: f64) -> Vec<Complex<f64>> {
    let n = r.len().isqrt();
    for j in 0..n {
        r[j * n + j] *= 1.0 + libm::pow(10.0, -margin_db / 10.0);
    }
    r
}

/// What `mic` hears at `hz` of a point at `from`, straight there: 1 for an omni a metre off, and
/// the bass a directional mic gains up close.
pub fn direct(mic: &Mic, from: Point, hz: f64) -> Complex<f64> {
    let v = less(from, mic.at);
    let r = length(v);
    let kr = TAU * hz / SOUND * r;
    let q = (1.0 - mic.p) * dot(v, mic.aim) / r;
    Complex::new(mic.p + q, -q / kr) * Complex::new(libm::cos(kr), -libm::sin(kr)) / r
}

/// `x`'s spectrum at `hz` alone, `x[0]` being time zero.
pub fn at_hz(x: &[f64], hz: f64, rate: u32) -> Complex<f64> {
    let w = TAU * hz / rate as f64;
    let turn = Complex::new(libm::cos(w), -libm::sin(w));
    let mut sum = Complex::new(0.0, 0.0);
    for (b, block) in x.chunks(1024).enumerate() {
        let a = w * (b * 1024) as f64;
        let mut z = Complex::new(libm::cos(a), -libm::sin(a));
        for v in block {
            sum += z * *v;
            z *= turn;
        }
    }
    sum
}

/// The rig of `BRIEF-moldymike.md`, for a mouth at `mouth` talking along +y: the close mic, 15 cm
/// ahead, its pattern `p`; the near pair, 20 cm each side of it, the talker's left first; the omni
/// 15 cm behind it; the figure-8 above that, its null on the mouth and its front to the talker's
/// right (the left, as you look at them); and the ring of three.
pub fn rig(mouth: Point, p: f64) -> Vec<Mic> {
    let at = |ahead: f64, side: f64, up: f64| plus(mouth, [side, ahead, up]);
    let back = [0.0, -1.0, 0.0];
    let mut mics = vec![
        Mic::new(at(0.15, 0.0, 0.0), back, p),
        Mic::new(at(0.15, -0.2, 0.0), back, 0.5),
        Mic::new(at(0.15, 0.2, 0.0), back, 0.5),
        Mic::new(at(0.30, 0.0, 0.0), back, 1.0),
        Mic::new(at(0.30, 0.0, 0.05), [1.0, 0.0, 0.0], 0.0),
    ];
    for (round, r, up) in [(-1.2, 0.6, 0.0), (1.2, 0.9, 0.2), (0.4, 0.75, -0.2)] {
        let x = at(r * libm::cos(round), r * libm::sin(round), up);
        mics.push(Mic::new(x, less(mouth, x), 0.5));
    }
    mics
}
