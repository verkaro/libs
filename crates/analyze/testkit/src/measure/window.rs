//! A spectrum through a window, and the tones in it: each read between the bins, and told from the
//! window's own skirt round a louder one.

use std::f64::consts::{PI, TAU};

use realfft::RealFftPlanner;

/// What a stretch is faded by before its spectrum. Each is a sum of cosines, so what it does to a tone
/// is known everywhere, and not only on a bin.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Window {
    /// None at all. Exact for whole cycles, and wrong by a lot for anything else.
    Rectangular,
    /// Its skirt is 31 dB down, and falls fast.
    Hann,
    /// Harris's four terms, 1978: 92 dB down.
    BlackmanHarris,
    /// Albrecht's seven terms, 2001: 180 dB down, and tones seven bins apart to be told apart.
    BlackmanHarris7,
}

impl Window {
    pub const ALL: [Window; 4] =
        [Window::Rectangular, Window::Hann, Window::BlackmanHarris, Window::BlackmanHarris7];

    pub fn name(self) -> &'static str {
        match self {
            Window::Rectangular => "rectangular",
            Window::Hann => "hann",
            Window::BlackmanHarris => "blackman-harris",
            Window::BlackmanHarris7 => "blackman-harris-7",
        }
    }

    fn terms(self) -> &'static [f64] {
        match self {
            Window::Rectangular => &[1.0],
            Window::Hann => &[0.5, 0.5],
            Window::BlackmanHarris => &[0.35875, 0.48829, 0.14128, 0.01168],
            Window::BlackmanHarris7 => &[
                0.27105140069342,
                0.43329793923448,
                0.21812299954311,
                0.06592544638803,
                0.01081174209837,
                0.00077658482522,
                0.00001388721735,
            ],
        }
    }

    /// Half its main lobe, in bins: two tones nearer than this aren't told apart.
    pub fn lobe(self) -> usize {
        self.terms().len()
    }

    /// Its value at sample `k` of `n`, periodic.
    pub fn at(self, k: usize, n: usize) -> f64 {
        let t = TAU * k as f64 / n as f64;
        self.terms()
            .iter()
            .enumerate()
            .map(|(j, a)| if j % 2 == 0 { 1.0 } else { -1.0 } * a * libm::cos(j as f64 * t))
            .sum()
    }

    /// What it shows of a tone `bins` away from it, against what it shows on it: 1 at 0.
    pub fn skirt(self, bins: f64) -> f64 {
        let sinc = |d: f64| if d.abs() < 1e-12 { 1.0 } else { libm::sin(PI * d) / (PI * d) };
        let a = self.terms();
        let rest = a.iter().enumerate().skip(1);
        let sum: f64 = rest.map(|(j, a)| 0.5 * a * (sinc(bins - j as f64) + sinc(bins + j as f64))).sum();
        ((a[0] * sinc(bins) + sum) / a[0]).abs()
    }
}

/// A tone in a [`Spectrum`]: where, and a sine's amplitude.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    pub hz: f64,
    pub amp: f64,
    /// How far from a bin it is, in bins. Through no window, more than a hair says the stretch isn't
    /// whole cycles.
    pub off: f64,
}

/// A stretch's spectrum through a [`Window`].
#[derive(Clone, Debug)]
pub struct Spectrum {
    pub rate: u32,
    pub window: Window,
    /// Samples in the stretch.
    pub len: usize,
    /// The mean, as the window weighs it: taken out first, so it hides nothing low.
    pub dc: f64,
    /// Each bin as a sine's amplitude, bin `k` at `k · rate / len` Hz.
    pub bins: Vec<f64>,
}

/// How far out the skirt is worked out bin by bin; past it, it falls at least as 1 over the distance.
const NEAR: usize = 64;

impl Spectrum {
    /// Of all of `x`, which has at least two samples.
    pub fn new(x: &[f64], rate: u32, window: Window) -> Spectrum {
        let n = x.len();
        let w: Vec<f64> = (0..n).map(|k| window.at(k, n)).collect();
        let sum: f64 = w.iter().sum();
        let dc = x.iter().zip(&w).map(|(x, w)| x * w).sum::<f64>() / sum;
        let mut faded: Vec<f64> = x.iter().zip(&w).map(|(x, w)| (x - dc) * w).collect();
        let fft = RealFftPlanner::<f64>::new().plan_fft_forward(n);
        let mut out = fft.make_output_vec();
        fft.process(&mut faded, &mut out).expect("sizes from the plan");
        // Nyquist's bin, like DC's, has no twin to share with.
        let twin = |k: usize| if k == 0 || 2 * k == n { 1.0 } else { 2.0 };
        let bins = out.iter().enumerate().map(|(k, c)| twin(k) * c.norm() / sum).collect();
        Spectrum { rate, window, len: n, dc, bins }
    }

    pub fn hz(&self, bin: f64) -> f64 {
        bin * self.rate as f64 / self.len as f64
    }

    /// The tone whose top bin is `k`. How far it is from the bin follows from the bigger bin beside it:
    /// the window says what the two are to each other at every distance.
    fn tone(&self, k: usize) -> Tone {
        let (below, above) = (self.bins[k - 1], self.bins.get(k + 1).copied().unwrap_or(0.0));
        let (side, beside) = if above >= below { (1.0, above) } else { (-1.0, below) };
        let want = beside / self.bins[k];
        let (mut lo, mut hi) = (0.0, 0.5);
        for _ in 0..50 {
            let d = 0.5 * (lo + hi);
            if self.window.skirt(1.0 - d) < want * self.window.skirt(d) { lo = d } else { hi = d }
        }
        let off = 0.5 * (lo + hi);
        // On a bin but for the arithmetic: say so.
        let off = if off < 1e-9 { 0.0 } else { off };
        Tone {
            hz: self.hz(k as f64 + side * off),
            amp: self.bins[k] / self.window.skirt(off),
            off: side * off,
        }
    }

    /// The tones at `least` or over, loudest first, `most` of them at the most, and how many more there
    /// were. A bump in a louder one's skirt isn't one: a tone has to stand 6 dB over what the window
    /// makes there of those louder than it, and one that only just does is read that much out.
    pub fn tones(&self, least: f64, most: usize) -> (Vec<Tone>, usize) {
        let b = &self.bins;
        // The most the skirt can be, each whole bin away and half a bin to either side.
        let skirt: Vec<f64> = (0..=NEAR)
            .map(|d| (-5..=5).map(|e| self.window.skirt(d as f64 + e as f64 / 10.0)).fold(0.0, f64::max))
            .collect();
        let skirt = |d: usize| if d <= NEAR { skirt[d] } else { skirt[NEAR] * NEAR as f64 / d as f64 };
        let mut tops: Vec<usize> = (1..b.len())
            .filter(|&k| b[k] > 0.5 * least && b[k] >= b[k - 1] && b.get(k + 1).is_none_or(|n| b[k] > *n))
            .collect();
        tops.sort_by(|&i, &j| b[j].total_cmp(&b[i]));
        let (mut out, mut at, mut more): (Vec<Tone>, Vec<(usize, f64)>, usize) = (vec![], vec![], 0);
        for k in tops {
            let tone = self.tone(k);
            // Each louder one, and its twins the other side of DC and of Nyquist.
            let from = |j: usize| skirt(k.abs_diff(j)) + skirt(k + j) + skirt(self.len - k - j);
            let under: f64 = at.iter().map(|(j, amp)| amp * from(*j)).sum();
            if tone.amp < least || tone.amp <= 2.0 * under {
                continue;
            }
            if out.len() < most {
                at.push((k, tone.amp));
                out.push(tone);
            } else {
                more += 1;
            }
        }
        (out, more)
    }
}

/// The parts of `x` in step with `hz` and a quarter turn from it, through `window`: a sine's amplitude
/// and phase at any frequency, on a bin or not.
pub fn phasor(x: &[f64], hz: f64, rate: u32, window: Window) -> (f64, f64) {
    let (n, w) = (x.len(), TAU * hz / rate as f64);
    let (mut re, mut im, mut sum) = (0.0, 0.0, 0.0);
    for (k, v) in x.iter().enumerate() {
        let g = window.at(k, n);
        let (s, c) = (libm::sin(w * k as f64), libm::cos(w * k as f64));
        (re, im, sum) = (re + g * v * c, im + g * v * s, sum + g);
    }
    (2.0 * re / sum, 2.0 * im / sum)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{noise, sine};

    const R: u32 = 48_000;

    fn db(x: f64) -> f64 {
        20.0 * x.log10()
    }

    #[test]
    fn the_windows_are_as_deep_as_their_papers_say() {
        for (w, past, want) in [
            (Window::Rectangular, 1, -13.26),
            (Window::Hann, 2, -31.47),
            (Window::BlackmanHarris, 4, -92.0),
            (Window::BlackmanHarris7, 7, -180.4),
        ] {
            let top = (past * 100..6000).map(|d| w.skirt(d as f64 / 100.0)).fold(0.0, f64::max);
            assert!((db(top) - want).abs() < 0.6, "{}: {:.2}", w.name(), db(top));
            assert_eq!(w.lobe(), past);
        }
    }

    #[test]
    fn a_tone_between_the_bins_reads_its_frequency_and_level() {
        // A second less a bit, so nothing's on a bin.
        for w in [Window::Hann, Window::BlackmanHarris, Window::BlackmanHarris7] {
            let x: Vec<f64> = sine(997.3, 0.5, 47_001, R).iter().map(|v| v + 0.1).collect();
            let s = Spectrum::new(&x, R, w);
            let (tones, more) = s.tones(1e-4, 10);
            assert_eq!((tones.len(), more), (1, 0), "{}: {tones:?}", w.name());
            assert!((tones[0].hz - 997.3).abs() < 1e-3, "{}: {:?}", w.name(), tones[0]);
            assert!((tones[0].amp - 0.5).abs() < 1e-5, "{}: {:?}", w.name(), tones[0]);
            assert!((s.dc - 0.1).abs() < 1e-6, "{}: {}", w.name(), s.dc);
        }
    }

    #[test]
    fn a_quiet_tone_is_found_under_a_loud_one_and_the_skirt_isnt() {
        let x: Vec<f64> = sine(1000.3, 0.5, 47_001, R)
            .iter()
            .zip(sine(3000.9, 1e-7, 47_001, R))
            .map(|(a, b)| a + b)
            .collect();
        let (tones, _) = Spectrum::new(&x, R, Window::BlackmanHarris7).tones(1e-8, 10);
        assert_eq!(tones.len(), 2, "{tones:?}");
        assert!((tones[1].hz - 3000.9).abs() < 0.01 && (tones[1].amp - 1e-7).abs() < 1e-10, "{tones:?}");
        // Four terms' skirt is a seventh of it even there: found, and to within a bin and 2 dB.
        let (tones, _) = Spectrum::new(&x, R, Window::BlackmanHarris).tones(3e-8, 10);
        assert_eq!(tones.len(), 2, "{tones:?}");
        assert!((tones[1].hz - 3000.9).abs() < 1.03 && db(tones[1].amp / 1e-7).abs() < 2.0, "{tones:?}");
        // Under that skirt nothing's listed, neither it nor the skirt.
        let near: Vec<f64> =
            sine(1000.3, 0.5, 4001, R).iter().zip(sine(1400.0, 1e-7, 4001, R)).map(|(a, b)| a + b).collect();
        assert_eq!(Spectrum::new(&near, R, Window::Hann).tones(1e-9, 10).0.len(), 1);
    }

    #[test]
    fn whole_cycles_need_no_window() {
        let s = Spectrum::new(&sine(1000.0, 0.5, 4800, R), R, Window::Rectangular);
        let (tones, _) = s.tones(1e-9, 10);
        assert_eq!(tones.len(), 1, "{tones:?}");
        assert!((tones[0].amp - 0.5).abs() < 1e-12 && tones[0].hz == 1000.0, "{tones:?}");
        let s = Spectrum::new(&sine(1000.0, 0.5, 4790, R), R, Window::Rectangular);
        assert!(s.tones(1e-9, 1).0[0].off.abs() > 0.1);
    }

    #[test]
    fn whats_left_out_is_counted() {
        let (tones, more) = Spectrum::new(&noise(9600, 0.1, 3), R, Window::Hann).tones(1e-6, 5);
        assert_eq!(tones.len(), 5);
        assert!(more > 100, "{more}");
        assert!(tones.windows(2).all(|t| t[0].amp >= t[1].amp * 0.8), "{tones:?}");
    }

    #[test]
    fn a_phasor_is_a_sines_amplitude_and_phase() {
        let (c, s) = phasor(&sine(997.3, 0.5, 47_001, R), 997.3, R, Window::BlackmanHarris7);
        assert!(c.abs() < 1e-9 && (s - 0.5).abs() < 1e-9, "{c:e} {s}");
    }
}
