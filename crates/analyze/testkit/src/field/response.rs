//! What a mic hears of a point in a shoebox room: image sources, the near field's bass with them,
//! laid down between the frames they fall between.
//!
//! Everything is made in time and nothing by a transform, so nothing can wrap round: a response is
//! exact zeros until half the kernel's width before its sound arrives. (moldymike's first
//! simulation had a filter that put energy ahead of time zero. It came round again a second later,
//! and the pauses heard it.)

use super::{Mic, Point, SOUND, dot, length, less};
use dsp_biquad::Biquad;
use std::f64::consts::{FRAC_1_SQRT_2, PI};
use std::sync::OnceLock;

/// The frame a response counts its time from: a sound that took no time at all would be centred
/// here, to leave room for the front half of the kernel.
pub const LEAD: usize = HALF;

/// Half the kernel's width, in frames.
const HALF: usize = 8;

/// How finely a frame is divided.
const PHASES: usize = 1024;

/// Every response is high-passed here, twice over, 24 dB an octave: no room, mic or mouth goes to
/// DC, and the near field's bass would.
pub const LOW: f64 = 30.0;

/// How long that filter takes to fall silent, s.
pub(crate) const RING: f64 = 0.15;

/// What one mic hears of one point, by when it arrives. All three are the same length and from the
/// same time zero ([`LEAD`]), and they add up to the whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Response {
    pub direct: Vec<f64>,
    /// Reflections, to 60 ms from when the sound was made.
    pub early: Vec<f64>,
    /// What comes after.
    pub late: Vec<f64>,
}

impl Response {
    /// The three added.
    pub fn whole(&self) -> Vec<f64> {
        self.direct.iter().zip(&self.early).zip(&self.late).map(|((d, e), l)| d + e + l).collect()
    }
}

/// A windowed sinc at every phase, and its running integral, each as its steps from frame to frame:
/// summed up, they're the thing itself on the frames. One row a phase, the two side by side.
struct Kernel(Vec<[[f64; 2]; WIDE]>);

/// The frames those steps take.
const WIDE: usize = 2 * HALF + 1;

fn kernel() -> &'static Kernel {
    static K: OnceLock<Kernel> = OnceLock::new();
    K.get_or_init(|| {
        let half = HALF as f64;
        let h = |x: f64| {
            if x.abs() >= half {
                0.0
            } else if x == 0.0 {
                1.0
            } else {
                libm::sin(PI * x) / (PI * x) * (0.5 + 0.5 * libm::cos(PI * x / half))
            }
        };
        // The integral from the kernel's start to every division of every frame, by Simpson's rule.
        let grid = |i: usize| i as f64 / PHASES as f64 - half;
        let mut sum = vec![0.0; 2 * HALF * PHASES + 1];
        for i in 1..sum.len() {
            let (a, b) = (grid(i - 1), grid(i));
            sum[i] = sum[i - 1] + (h(a) + 4.0 * h(0.5 * (a + b)) + h(b)) / (6.0 * PHASES as f64);
        }
        // At tap k the kernel stands at k − (HALF − 1) − phase.
        let upto = |k: usize, phase: usize| {
            let i = ((k + 1) * PHASES).saturating_sub(phase);
            sum[i.min(sum.len() - 1)]
        };
        let tap = |k: usize, phase: usize| h(k as f64 + 1.0 - half - phase as f64 / PHASES as f64);
        let step = |k: usize, ph: usize| match k {
            0 => [tap(0, ph), upto(0, ph)],
            _ => [tap(k, ph) - tap(k - 1, ph), upto(k, ph) - upto(k - 1, ph)],
        };
        Kernel((0..PHASES).map(|ph| std::array::from_fn(|k| step(k, ph))).collect())
    })
}

/// A response being laid down, as its steps from frame to frame.
struct Bench(Vec<f64>);

impl Bench {
    fn new(n: usize) -> Bench {
        Bench(vec![0.0; n])
    }

    /// `a` at `delay` frames, and `b` integrated from there on. Past the end, nothing.
    #[inline]
    fn add(&mut self, k: &Kernel, delay: f64, a: f64, b: f64) {
        let (i, ph) = split(delay);
        let Some(to) = self.0.get_mut(i + LEAD + 1 - HALF..).and_then(|x| x.first_chunk_mut::<WIDE>()) else {
            return;
        };
        for (y, [tap, sum]) in to.iter_mut().zip(&k.0[ph]) {
            *y += a * tap + b * sum;
        }
    }

    /// The steps summed up.
    fn summed(mut self) -> Vec<f64> {
        let mut sum = 0.0;
        for y in &mut self.0 {
            sum += *y;
            *y = sum;
        }
        self.0
    }

    /// Summed up and high-passed.
    fn done(self, rate: f64) -> Vec<f64> {
        let mut x = self.summed();
        let low = Biquad::highpass(LOW, FRAC_1_SQRT_2, rate);
        low.run(&mut x);
        low.run(&mut x);
        x
    }
}

/// A delay of 0 or more as whole frames and a phase.
#[inline]
fn split(delay: f64) -> (usize, usize) {
    let i = delay as usize;
    let ph = ((delay - i as f64) * PHASES as f64 + 0.5) as usize;
    if ph == PHASES { (i + 1, 0) } else { (i, ph) }
}

/// What every surface of a room of `size` sends back, as a pressure, for it to die 60 dB in `t60` s
/// (Eyring's formula).
pub fn reflection(size: Point, t60: f64) -> f64 {
    let [x, y, z] = size;
    let surface = 2.0 * (x * y + y * z + x * z);
    libm::exp(-0.161 * x * y * z / (surface * t60) / 2.0)
}

/// The images of `s` along one side `l` long, near enough to count, each with what the walls have
/// left of it.
fn along(s: f64, l: f64, back: f64, reach: f64) -> Vec<(f64, f64)> {
    let n = (reach / (2.0 * l)) as i32 + 2;
    let mut out = vec![(s, 1.0)];
    for q in 0..2 {
        for m in -n..=n {
            if (q, m) != (0, 0) {
                let at = if q == 0 { s } else { -s } + 2.0 * m as f64 * l;
                out.push((at, libm::pow(back, ((m - q).abs() + m.abs()) as f64)));
            }
        }
    }
    out
}

/// What `mic` hears of a point at `from` in a room of `size`, every surface sending back `back`:
/// every image whose sound arrives within `secs`. Early ends at `early` s.
pub fn images(size: Point, back: f64, from: Point, mic: &Mic, early: f64, secs: f64, rate: u32) -> Response {
    let k = kernel();
    let fs = rate as f64;
    let n = ((secs + RING) * fs) as usize + 4 * HALF;
    let reach = secs * SOUND;
    let sides: Vec<Vec<(f64, f64)>> =
        (0..3).map(|i| along(from[i], size[i], back, reach + length(size))).collect();
    let mut made = [Bench::new(n), Bench::new(n), Bench::new(n)];
    let q = 1.0 - mic.p;
    for (ix, &(x, gx)) in sides[0].iter().enumerate() {
        let vx = x - mic.at[0];
        for (iy, &(y, gy)) in sides[1].iter().enumerate() {
            let vy = y - mic.at[1];
            let flat = vx * vx + vy * vy;
            if flat > reach * reach {
                continue;
            }
            for (iz, &(z, gz)) in sides[2].iter().enumerate() {
                let vz = z - mic.at[2];
                let r = (flat + vz * vz).sqrt();
                if r > reach {
                    continue;
                }
                let part = match ix + iy + iz {
                    0 => 0,
                    _ if r <= early * SOUND => 1,
                    _ => 2,
                };
                let g = gx * gy * gz / r;
                let side = q * (vx * mic.aim[0] + vy * mic.aim[1] + vz * mic.aim[2]) / r;
                made[part].add(k, r / SOUND * fs, g * (mic.p + side), g * side * SOUND / (r * fs));
            }
        }
    }
    let [mut direct, mut early_part, late] = made.map(|b| b.done(fs));
    // What's left of the filter's ringing is 170 dB down: exact zeros from there, which cost nothing.
    let over = |secs: f64| (((secs + RING) * fs) as usize + 4 * HALF).min(n);
    let straight = length(less(from, mic.at)) / SOUND;
    direct[over(straight)..].fill(0.0);
    early_part[over(early)..].fill(0.0);
    Response { direct, early: early_part, late }
}

/// A tail with no images in it: from each of `waves` (a direction, and noise already dying, from
/// the moment the sound was made) a plane wave crossing the mic, `n` frames long. `from` is where
/// the waves are in step.
pub(crate) fn tail(waves: &[(Point, Vec<f64>)], from: Point, mic: &Mic, n: usize, rate: u32) -> Vec<f64> {
    let k = kernel();
    let mut b = Bench::new(n);
    let off = less(mic.at, from);
    for (way, noise) in waves {
        let late = -dot(*way, off) / SOUND * rate as f64;
        let g = mic.plane(*way);
        for (i, v) in noise.iter().enumerate().filter(|(_, v)| **v != 0.0) {
            let delay = i as f64 + late;
            if delay >= 0.0 {
                b.add(k, delay, g * v, 0.0);
            }
        }
    }
    b.done(rate as f64)
}

/// A plane wave from `way` at `mic`, `g` loud, `lead` s after it passes `centre`: a kernel and
/// nothing more, not high-passed.
pub(crate) fn plane(way: Point, g: f64, centre: Point, lead: f64, mic: &Mic, rate: u32) -> Vec<f64> {
    let delay = (lead - dot(way, less(mic.at, centre)) / SOUND).max(0.0) * rate as f64;
    let mut b = Bench::new((2.0 * lead * rate as f64) as usize + 4 * HALF);
    b.add(kernel(), delay, g * mic.plane(way), 0.0);
    b.summed()
}
