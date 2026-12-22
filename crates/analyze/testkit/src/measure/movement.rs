//! What moves: a steady tone's level and phase over time, and the rate and depth of a level or a
//! pitch that goes up and down.

use std::f64::consts::TAU;

/// The amplitude of a tone of `hz` all along `x`, from two samples a quarter of a cycle apart at each
/// place: `(samples from x's start, amplitude)`. Exact for a steady sine whatever its phase, and as
/// quick as the quarter cycle; harmonics ripple it. At 0 Hz it's each sample's size.
pub fn envelope(x: &[f64], hz: f64, rate: u32) -> Vec<(f64, f64)> {
    if hz <= 0.0 {
        return x.iter().enumerate().map(|(k, v)| (k as f64, v.abs())).collect();
    }
    let d = ((rate as f64 / hz / 4.0).round() as usize).max(1);
    let w = TAU * hz * d as f64 / rate as f64;
    let (s, c) = (libm::sin(w), libm::cos(w));
    x.iter()
        .zip(x.iter().skip(d))
        .enumerate()
        .map(|(k, (a, b))| {
            (k as f64 + 0.5 * d as f64, ((a * a + b * b - 2.0 * a * b * c).max(0.0)).sqrt() / s.abs())
        })
        .collect()
}

/// A tone of `hz` read every `hop` samples, a `hop` of whole cycles: its amplitude and its phase, each
/// over four hops through a Hann window, so a tone that has moved off `hz` isn't read with its own
/// mirror image in it (over a single cycle, 5% off read 3% too deep).
pub fn track(x: &[f64], hz: f64, rate: u32, hop: usize) -> Vec<(f64, f64)> {
    let n = 4 * hop;
    let hann: Vec<f64> = (0..n).map(|k| 1.0 - libm::cos(TAU * k as f64 / n as f64)).collect();
    (0..(x.len() + hop).saturating_sub(n) / hop)
        .map(|at| {
            // The window begins on a whole cycle, so the phase is read from there.
            let shaped: Vec<f64> = x[at * hop..][..n].iter().zip(&hann).map(|(v, h)| v * h).collect();
            crate::measure::tone(&shaped, hz, rate, 0, n)
        })
        .collect()
}

/// How far a [`track`] of `hz` is from `hz` between each reading and the next, in cents: by how much
/// its phase turned. True while it turns less than half a turn a hop.
pub fn cents(track: &[(f64, f64)], hz: f64, rate: u32, hop: usize) -> Vec<f64> {
    let per_hop = hop as f64 * hz / rate as f64;
    track
        .windows(2)
        .map(|w| {
            let turn = (w[1].1 - w[0].1) / TAU;
            1200.0 * libm::log2(1.0 + (turn - turn.round()) / per_hop)
        })
        .collect()
}

/// Something going up and down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Modulation {
    /// Cycles a second.
    pub rate: f64,
    /// From its lowest to its highest, in what it was given in.
    pub depth: f64,
    /// Its middle.
    pub mean: f64,
    /// How much of what moves is a sine at `rate`, 0 to 1: a triangle is 0.99, noise near 0.
    pub sure: f64,
}

/// The rate and depth of `x`, readings `per_sec` a second: the sine that fits it best, and then the
/// span of its shape, folded onto one cycle. Needs a cycle and a half of it. `None` if there are fewer
/// than 16 readings or they never move.
pub fn modulation(x: &[f64], per_sec: f64) -> Option<Modulation> {
    let n = x.len();
    let mean = crate::measure::dc(x);
    let all: f64 = x.iter().map(|v| (v - mean) * (v - mean)).sum();
    let size = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    if n < 16 || all.sqrt() <= 1e-12 * size * (n as f64).sqrt() {
        return None;
    }
    // Where to look: the largest bin, zeros after it so the bins are close.
    let mut long = vec![0.0; 4 * n];
    for (k, v) in x.iter().enumerate() {
        long[k] = (v - mean) * (0.5 - 0.5 * libm::cos(TAU * (k as f64 + 0.5) / n as f64));
    }
    let bins = crate::measure::spectrum(&long);
    let top = (3..bins.len()).max_by(|&a, &b| bins[a].total_cmp(&bins[b]))?;
    // The best sine near it, by thirds, in cycles a reading.
    let (mut lo, mut hi) = ((top as f64 - 3.0) / (4 * n) as f64, (top as f64 + 3.0) / (4 * n) as f64);
    lo = lo.max(0.25 / n as f64);
    for _ in 0..60 {
        let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if left(x, a).0 < left(x, b).0 { hi = b } else { lo = a }
    }
    let f = 0.5 * (lo + hi);
    let (rest, middle) = left(x, f);
    // Folded onto one cycle, the mean of each part of it.
    let parts = (n / 4).clamp(4, 128);
    let mut fold = vec![(0.0, 0usize); parts];
    for (k, v) in x.iter().enumerate() {
        let p = ((k as f64 * f).fract() * parts as f64) as usize;
        let b = &mut fold[p.min(parts - 1)];
        *b = (b.0 + v, b.1 + 1);
    }
    let shape = fold.iter().filter(|b| b.1 > 0).map(|b| b.0 / b.1 as f64);
    let (low, high) = shape.fold((f64::MAX, f64::MIN), |(l, h), v| (l.min(v), h.max(v)));
    Some(Modulation {
        rate: f * per_sec,
        depth: high - low,
        mean: middle,
        sure: (1.0 - rest / all).clamp(0.0, 1.0),
    })
}

/// What's left of `x`, squared and summed, when the constant and the sine of `f` cycles a reading
/// that fit it best are taken out; and the constant.
fn left(x: &[f64], f: f64) -> (f64, f64) {
    // Normal equations for [1, cos, sin], eliminated in order.
    let mut m = [[0.0f64; 4]; 3];
    let row = |k: usize| {
        let a = TAU * f * k as f64;
        [1.0, libm::cos(a), libm::sin(a)]
    };
    for (k, v) in x.iter().enumerate() {
        let r = row(k);
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] += r[i] * r[j];
            }
            m[i][3] += r[i] * v;
        }
    }
    for i in 0..3 {
        for j in i + 1..3 {
            let k = m[j][i] / m[i][i];
            let (above, below) = m.split_at_mut(j);
            below[0].iter_mut().zip(&above[i]).for_each(|(b, a)| *b -= k * a);
        }
    }
    let s = m[2][3] / m[2][2];
    let c = (m[1][3] - m[1][2] * s) / m[1][1];
    let d = (m[0][3] - m[0][2] * s - m[0][1] * c) / m[0][0];
    let rest = x.iter().enumerate().map(|(k, v)| {
        let r = row(k);
        v - d - c * r[1] - s * r[2]
    });
    (rest.map(|e| e * e).sum(), d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::sine;

    #[test]
    fn an_envelope_is_the_tones_size_at_any_phase_and_rate() {
        for rate in [44_100, 48_000, 96_000] {
            for hz in [50.0, 1000.0, 10_000.0] {
                for (_, a) in envelope(&sine(hz, 0.3, 2000, rate), hz, rate) {
                    assert!((a - 0.3).abs() < 1e-9, "{hz} at {rate}: {a}");
                }
            }
        }
        assert_eq!(envelope(&[-0.5, 0.25], 0.0, 48_000), [(0.0, 0.5), (1.0, 0.25)]);
    }

    #[test]
    fn a_tremolo_and_a_vibrato_read_their_dials() {
        for rate in [44_100u32, 48_000, 96_000] {
            // A tone whose cycle is a whole number of samples: a reading a cycle.
            let (hop, hz, r) = (48, rate as f64 / 48.0, rate as f64);
            for speed in [0.5, 2.0, 7.3] {
                let n = 8 * rate as usize;
                let swing = |k: usize| libm::sin(TAU * speed * k as f64 / r);
                // ±6 dB.
                let x: Vec<f64> = sine(hz, 0.1, n, rate)
                    .iter()
                    .enumerate()
                    .map(|(k, v)| v * crate::level(6.0 * swing(k)))
                    .collect();
                let db: Vec<f64> = track(&x, hz, rate, hop).iter().map(|t| crate::db(t.0)).collect();
                let m = modulation(&db, r / hop as f64).unwrap();
                assert!((m.rate / speed - 1.0).abs() < 0.01, "{speed} at {rate}: {m:?}");
                assert!((m.depth / 12.0 - 1.0).abs() < 0.02, "{speed} at {rate}: {m:?}");
                assert!((m.mean + 20.0).abs() < 0.01 && m.sure > 0.999, "{m:?}");
                // A delay moved ±1 ms: the pitch moves by the delay's slope.
                let late = 0.001;
                let x: Vec<f64> =
                    (0..n).map(|k| 0.1 * libm::sin(TAU * hz * (k as f64 / r - late * swing(k)))).collect();
                let c = cents(&track(&x, hz, rate, hop), hz, rate, hop);
                let m = modulation(&c, r / hop as f64).unwrap();
                let slope = TAU * speed * late;
                let want = 1200.0 * libm::log2((1.0 + slope) / (1.0 - slope));
                assert!((m.rate / speed - 1.0).abs() < 0.01, "{speed} at {rate}: {m:?}");
                assert!((m.depth / want - 1.0).abs() < 0.02, "{speed} at {rate}: {m:?} against {want}");
            }
        }
    }

    #[test]
    fn a_triangle_is_its_span_noise_isnt_sure_and_still_is_nothing() {
        let tri: Vec<f64> = (0..4000)
            .map(|k| {
                let p = (k as f64 * 0.0031).fract();
                4.0 * (p - 0.5).abs() - 1.0
            })
            .collect();
        let m = modulation(&tri, 1000.0).unwrap();
        assert!((m.rate - 3.1).abs() < 0.031 && (m.depth / 2.0 - 1.0).abs() < 0.02, "{m:?}");
        assert!(m.sure > 0.98);
        let m = modulation(&crate::signal::noise(4000, 1.0, 3), 1000.0).unwrap();
        assert!(m.sure < 0.05, "{m:?}");
        assert_eq!(modulation(&[0.25; 100], 100.0), None);
        assert_eq!(modulation(&[0.0, 1.0], 100.0), None);
    }
}
