//! A process read from its impulse response. Only for one that's linear and doesn't change with
//! time: [`crate::measure::tone`] on a settled tone is for the rest.

use std::f64::consts::TAU;

/// What a process does at one frequency.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Response {
    /// The gain, 1.0 passes.
    pub gain: f64,
    /// The phase, radians, −π to π.
    pub phase: f64,
    /// The group delay, samples: how the phase falls with frequency, there.
    pub delay: f64,
}

/// The response at `hz` of the process that gave `h` back for an impulse at `h[0]`: its transform
/// there, exact for all of `h` that's given. The delay is the phase's slope worked out, not read off
/// two phases: the transform of `n·h[n]` over that of `h`.
pub fn response(h: &[f64], hz: f64, rate: u32) -> Response {
    let w = TAU * hz / rate as f64;
    let (mut re, mut im, mut nre, mut nim) = (0.0, 0.0, 0.0, 0.0);
    for (n, v) in h.iter().enumerate() {
        if *v == 0.0 {
            continue;
        }
        let n = n as f64;
        let (c, s) = (v * libm::cos(w * n), -v * libm::sin(w * n));
        re += c;
        im += s;
        nre += n * c;
        nim += n * s;
    }
    let power = re * re + im * im;
    Response { gain: power.sqrt(), phase: libm::atan2(im, re), delay: (nre * re + nim * im) / power }
}

/// How late the process is that gave `h` back for an impulse at `h[0]`, in samples: where its largest
/// sample is, and the fraction of a sample more or less only where its phase is a straight line, as a
/// delay's is. A filter's phase isn't, so a filter alone reads 0. `None` if nothing came back.
pub fn latency(h: &[f64], rate: u32) -> Option<f64> {
    let at = crate::measure::peak_at(h);
    let sign = h.get(at)?.signum();
    if h[at] == 0.0 {
        return None;
    }
    // What rings on under a billionth of the peak says nothing about a hundredth of a sample.
    let end = h.iter().rposition(|v| v.abs() > 1e-9 * h[at].abs()).unwrap_or(at);
    let h = &h[..=end];
    // The phase left when the whole samples are taken out, across the band that passes, short of
    // Nyquist (7/16 of the rate), where a fraction of a sample can't be a straight line.
    let band: Vec<(f64, f64, f64)> = (1..=56)
        .map(|k| {
            let hz = k as f64 * rate as f64 / 128.0;
            let (w, r) = (TAU * hz / rate as f64, response(h, hz, rate));
            let left = r.phase + w * at as f64;
            let (s, c) = (sign * libm::sin(left), sign * libm::cos(left));
            (w, r.gain, libm::atan2(s, c))
        })
        .collect();
    let top = band.iter().fold(0.0f64, |m, b| m.max(b.1));
    let passes: Vec<_> = band.into_iter().filter(|b| b.1 > 0.5 * top).collect();
    let (num, den) = passes.iter().fold((0.0, 0.0), |(n, d), (w, _, p)| (n - w * p, d + w * w));
    let more = num / den;
    let straight = passes.iter().all(|(w, _, p)| (p + w * more).abs() < 0.01);
    Some(at as f64 + if straight && more.abs() > 1e-6 { more } else { 0.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsp_biquad::Biquad;

    const R: u32 = 48_000;

    fn impulse(at: usize) -> Vec<f64> {
        crate::signal::impulse(R as usize, at, 1.0)
    }

    #[test]
    fn a_delay_is_its_phase_and_its_samples() {
        let h = impulse(37);
        assert_eq!(latency(&h, R), Some(37.0));
        let r = response(&h, 1000.0, R);
        assert!((r.gain - 1.0).abs() < 1e-12 && (r.delay - 37.0).abs() < 1e-9);
        // −2π·1000·37/48000 is more than half a turn: one turn back.
        assert!((r.phase - (TAU * (1.0 - 37.0 / 48.0))).abs() < 1e-9, "{}", r.phase);
        assert_eq!(latency(&[0.0; 8], R), None);
        assert_eq!(latency(&[], R), None);
    }

    #[test]
    fn half_a_sample_is_read() {
        // A windowed sinc at 40.5 and at 40.2, right way up and turned over.
        for (at, sign) in [(40.5, 1.0), (40.2, 1.0), (40.5, -1.0)] {
            let h: Vec<f64> = (0..82)
                .map(|k| {
                    let t = k as f64 - at;
                    let x = std::f64::consts::PI * t;
                    let hann = 0.5 + 0.5 * libm::cos(x / 41.0);
                    sign * if t == 0.0 { 1.0 } else { libm::sin(x) / x * hann }
                })
                .collect();
            let got = latency(&h, R).unwrap();
            assert!((got - at).abs() < 0.01, "{got} against {at}");
            assert!((response(&h, 1000.0, R).delay - at).abs() < 0.01);
        }
    }

    #[test]
    fn a_filter_is_its_formula_and_isnt_late() {
        let one = 0.9f64;
        let mut y = 0.0;
        let low: Vec<f64> = impulse(0)
            .iter()
            .map(|x| {
                y = (1.0 - one) * x + one * y;
                y
            })
            .collect();
        assert_eq!(latency(&low, R), Some(0.0));
        let mut peak = impulse(0);
        Biquad::peak(1000.0, 1.0, 6.0, R as f64).run(&mut peak);
        assert_eq!(latency(&peak, R), Some(0.0));
        for hz in [20.0, 1000.0, 15_000.0] {
            let w = TAU * hz / R as f64;
            let (re, im) = (1.0 - one * libm::cos(w), one * libm::sin(w));
            let r = response(&low, hz, R);
            assert!((r.gain - (1.0 - one) / libm::hypot(re, im)).abs() < 1e-12);
            assert!((r.phase + libm::atan2(im, re)).abs() < 1e-12);
            // The slope, against the formula's own by a small step.
            let phase = |w: f64| -libm::atan2(one * libm::sin(w), 1.0 - one * libm::cos(w));
            let slope = -(phase(w + 1e-5) - phase(w - 1e-5)) / 2e-5;
            assert!((r.delay - slope).abs() < 1e-6, "{hz}: {} against {slope}", r.delay);
        }
    }
}
