//! Twice the rate and back, with almost no delay (2026-12-14, for mogi): a half-band of two
//! chains of allpasses, one for every other sample (Valenzuela and Constantinides' polyphase
//! IIR half-band), for work done at twice the rate a sample at a time or a block at a time.
//!
//! - **Flat to 20 kHz** at 44.1 kHz and up, and **more than 100 dB down** from where what would
//!   fold back under 20 kHz begins.
//! - **A few samples late,** unlike a linear-phase half-band's dozens. Its phase isn't linear:
//!   for an instrument, not for a sound that must null against itself.
//! - **The same bits** on every machine (the coefficients through `libm`, a test pinning them)
//!   and at any block size. Nothing allocates, so it may run on JACK's thread.
//!
//! [`convert`](crate::convert) is the other thing: a whole sound, exactly, phase and all.

use std::f64::consts::PI;

/// Allpasses in all, shared between the two chains.
const COEFS: usize = 10;
/// The transition's width, a part of the higher rate: from 20 kHz at 88.2 kHz to its mirror
/// about the quarter.
const TRANSITION: f64 = 0.045;

/// The allpasses' coefficients, by the elliptic filter's series (its nome, then each pole).
fn design() -> [f64; COEFS] {
    let mut k = libm::tan((1.0 - 2.0 * TRANSITION) * PI / 4.0);
    k *= k;
    let kk = libm::pow(1.0 - k * k, 0.25);
    let e = 0.5 * (1.0 - kk) / (1.0 + kk);
    let e4 = e * e * e * e;
    let q = e * (1.0 + e4 * (2.0 + e4 * (15.0 + 150.0 * e4)));
    let order = (2 * COEFS + 1) as f64;
    std::array::from_fn(|i| {
        let c = (i + 1) as f64;
        let (mut num, mut sign) = (0.0, 1.0);
        for n in 0..16 {
            let n = n as f64;
            num += sign * libm::pow(q, n * (n + 1.0)) * libm::sin((2.0 * n + 1.0) * c * PI / order);
            sign = -sign;
        }
        let (mut den, mut sign) = (0.0, -1.0);
        for n in 1..16 {
            let n = n as f64;
            den += sign * libm::pow(q, n * n) * libm::cos(2.0 * n * c * PI / order);
            sign = -sign;
        }
        let ww = num * libm::pow(q, 0.25) / (den + 0.5);
        let ww2 = ww * ww;
        let x = libm::sqrt((1.0 - ww2 * k) * (1.0 - ww2 / k)) / (1.0 + ww2);
        (1.0 - x) / (1.0 + x)
    })
}

/// The two chains and their memory: the even coefficients are one, the odd the other.
#[derive(Clone, Copy, Debug)]
struct Chains {
    a: [f64; COEFS],
    /// Each allpass's last input and output.
    x: [f64; COEFS],
    y: [f64; COEFS],
}

impl Chains {
    fn new() -> Chains {
        Chains { a: design(), x: [0.0; COEFS], y: [0.0; COEFS] }
    }

    #[inline]
    fn chain(&mut self, mut v: f64, from: usize) -> f64 {
        for i in (from..COEFS).step_by(2) {
            let out = self.x[i] + self.a[i] * (v - self.y[i]);
            // Too small to hear is nothing: no slow, denormal numbers in a tail.
            let out = if out.abs() < 1e-30 { 0.0 } else { out };
            (self.x[i], self.y[i]) = (v, out);
            v = out;
        }
        v
    }

    fn reset(&mut self) {
        (self.x, self.y) = ([0.0; COEFS], [0.0; COEFS]);
    }
}

/// From twice the rate down to it.
#[derive(Clone, Copy, Debug)]
pub struct Down(Chains);

impl Default for Down {
    fn default() -> Down {
        Down::new()
    }
}

impl Down {
    pub fn new() -> Down {
        Down(Chains::new())
    }

    pub fn reset(&mut self) {
        self.0.reset();
    }

    /// Two samples in, `a` before `b`, one out.
    #[inline]
    pub fn pair(&mut self, a: f64, b: f64) -> f64 {
        0.5 * (self.0.chain(b, 0) + self.0.chain(a, 1))
    }

    /// A block: `x` is twice as long as `out`.
    pub fn run(&mut self, x: &[f64], out: &mut [f64]) {
        assert_eq!(x.len(), 2 * out.len(), "two in for each out");
        for (o, p) in out.iter_mut().zip(x.as_chunks::<2>().0) {
            *o = self.pair(p[0], p[1]);
        }
    }
}

/// From a rate up to twice it.
#[derive(Clone, Copy, Debug)]
pub struct Up(Chains);

impl Default for Up {
    fn default() -> Up {
        Up::new()
    }
}

impl Up {
    pub fn new() -> Up {
        Up(Chains::new())
    }

    pub fn reset(&mut self) {
        self.0.reset();
    }

    /// One sample in, two out, the first first.
    #[inline]
    pub fn one(&mut self, x: f64) -> (f64, f64) {
        (self.0.chain(x, 0), self.0.chain(x, 1))
    }

    /// A block: `out` is twice as long as `x`.
    pub fn run(&mut self, x: &[f64], out: &mut [f64]) {
        assert_eq!(out.len(), 2 * x.len(), "two out for each in");
        for (v, p) in x.iter().zip(out.as_chunks_mut::<2>().0) {
            (p[0], p[1]) = self.one(*v);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gain at `hz` through `Down`, running at `rate` in, and the sound's delay at low
    /// frequencies is what an impulse's centre says.
    fn down_gain(hz: f64, rate: f64) -> f64 {
        let n = 1 << 14;
        let mut d = Down::new();
        let x: Vec<f64> = (0..2 * n).map(|k| libm::sin(2.0 * PI * hz * k as f64 / rate)).collect();
        let mut y = vec![0.0; n];
        d.run(&x, &mut y);
        let tail = &y[n / 2..];
        (2.0 * tail.iter().map(|v| v * v).sum::<f64>() / tail.len() as f64).sqrt()
    }

    #[test]
    fn down_is_flat_to_20_khz_and_stops_what_would_fold_under_it() {
        for rate in [88_200.0, 96_000.0] {
            for hz in [100.0, 1000.0, 10_000.0, 20_000.0] {
                let db = 20.0 * down_gain(hz, rate).log10();
                assert!(db.abs() < 0.01, "{rate} {hz}: {db}");
            }
            // What's above rate/2 - 20 kHz folds back under 20 kHz.
            let mut hz = rate / 2.0 - 20_000.0;
            while hz < rate / 2.0 {
                let db = 20.0 * down_gain(hz, rate).log10();
                assert!(db < -100.0, "{rate} {hz}: {db}");
                hz += 171.0;
            }
        }
    }

    #[test]
    fn up_then_down_keeps_a_tone_and_adds_no_image() {
        let n = 1 << 14;
        let x: Vec<f64> = (0..n).map(|k| libm::sin(2.0 * PI * 3000.0 * k as f64 / 48_000.0)).collect();
        let (mut up, mut twice) = (Up::new(), vec![0.0; 2 * n]);
        up.run(&x, &mut twice);
        // The image, at 48 kHz less the tone, in the doubled stream.
        let bin = |hz: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (k, v) in twice.iter().enumerate().skip(n) {
                let a = 2.0 * PI * hz * k as f64 / 96_000.0;
                re += v * libm::cos(a);
                im += v * libm::sin(a);
            }
            2.0 * re.hypot(im) / n as f64
        };
        assert!((bin(3000.0) - 1.0).abs() < 0.01, "{}", bin(3000.0));
        assert!(bin(45_000.0) < 0.001, "{}", bin(45_000.0));
    }

    #[test]
    fn a_block_of_any_size_gives_the_same_samples() {
        let x: Vec<f64> = (0..4096).map(|k| libm::sin(k as f64 * k as f64 * 0.001)).collect();
        let mut whole = vec![0.0; 2048];
        Down::new().run(&x, &mut whole);
        for size in [1, 7, 64, 1000] {
            let (mut d, mut out) = (Down::new(), vec![0.0; 2048]);
            for (o, i) in out.chunks_mut(size).zip(x.chunks(2 * size)) {
                d.run(i, o);
            }
            assert_eq!(out, whole);
        }
    }

    /// The delay near the bottom, in samples at the lower rate.
    #[test]
    fn it_is_only_a_few_samples_late() {
        let mut d = Down::new();
        let (mut moment, mut sum) = (0.0, 0.0);
        for n in 0..2000 {
            let v = if n == 0 { 1.0 } else { 0.0 };
            let y = d.pair(v, v);
            moment += n as f64 * y;
            sum += y;
        }
        let late = moment / sum;
        assert!((0.0..5.0).contains(&late), "{late}");
    }

    #[test]
    fn the_coefficients_are_the_same_everywhere() {
        let a = design();
        assert!(a.windows(2).all(|w| w[0] < w[1]) && a[0] > 0.0 && a[COEFS - 1] < 1.0, "{a:?}");
        // As the taps are pinned: every bit of every coefficient.
        let hash =
            a.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ v.to_bits()).wrapping_mul(0x100_0000_01b3));
        assert_eq!(hash, 16_740_506_467_246_575_064, "{a:?}");
    }
}
