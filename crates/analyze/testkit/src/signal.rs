//! Test signals.

use std::f64::consts::TAU;

/// A sine of `hz` at `amp` (peak), `n` samples at `rate`, starting at phase 0.
pub fn sine(hz: f64, amp: f64, n: usize, rate: u32) -> Vec<f64> {
    (0..n).map(|k| amp * libm::sin(TAU * hz * k as f64 / rate as f64)).collect()
}

/// `x` faded in and out over `n` samples each, by a raised cosine.
pub fn faded(mut x: Vec<f64>, n: usize) -> Vec<f64> {
    let len = x.len();
    for k in 0..n.min(len / 2) {
        let g = 0.5 - 0.5 * libm::cos(std::f64::consts::PI * k as f64 / n as f64);
        x[k] *= g;
        x[len - 1 - k] *= g;
    }
    x
}

/// One segment of a stepped sweep: where it starts, how long it settles, how long it's
/// measured.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub hz: f64,
    pub start: usize,
    pub settle: usize,
    pub measure: usize,
}

/// The third-octave centres from 20 Hz to 20 kHz, each a whole number of 5 Hz, so 0.2 s holds
/// whole cycles of every one.
pub const THIRDS: [f64; 31] = [
    20.0, 25.0, 30.0, 40.0, 50.0, 65.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0, 500.0, 630.0,
    800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0, 8000.0, 10_000.0,
    12_500.0, 16_000.0, 20_000.0,
];

/// A stepped sweep: each of `freqs` as a sine of `amp`, faded in over 20 ms, settled for
/// `settle` s and measured over `measure` s (whole cycles of each, if `measure` is a whole
/// number of 0.2 s), one after another. Returns the signal and where each step lies.
pub fn stepped(freqs: &[f64], amp: f64, settle: f64, measure: f64, rate: u32) -> (Vec<f64>, Vec<Step>) {
    let (s, m) = ((settle * rate as f64) as usize, (measure * rate as f64) as usize);
    let mut x = Vec::with_capacity(freqs.len() * (s + m));
    let mut steps = vec![];
    for &hz in freqs {
        steps.push(Step { hz, start: x.len(), settle: s, measure: m });
        let mut seg = sine(hz, amp, s + m, rate);
        let fade = (0.02 * rate as f64) as usize;
        for (k, v) in seg.iter_mut().take(fade).enumerate() {
            *v *= 0.5 - 0.5 * libm::cos(std::f64::consts::PI * k as f64 / fade as f64);
        }
        x.extend(seg);
    }
    (x, steps)
}

/// A tone of `hz` that steps from level to level, each in dB of full scale and held `each`
/// seconds, its phase unbroken: for what a compressor does, and how fast. Returns the frame each
/// step starts at.
pub fn levels(hz: f64, dbs: &[f64], each: f64, rate: u32) -> (Vec<f64>, Vec<usize>) {
    let n = (each * rate as f64) as usize;
    let mut x = sine(hz, 1.0, n * dbs.len(), rate);
    for (x, db) in x.chunks_mut(n.max(1)).zip(dbs) {
        let g = crate::level(*db);
        x.iter_mut().for_each(|v| *v *= g);
    }
    (x, (0..dbs.len()).map(|k| k * n).collect())
}

/// A unit impulse at `at` in `n` samples of zero, `amp` high.
pub fn impulse(n: usize, at: usize, amp: f64) -> Vec<f64> {
    let mut x = vec![0.0; n];
    x[at] = amp;
    x
}

/// White noise, uniform in (−amp, amp), from a fixed seed: the same every time.
pub fn noise(n: usize, amp: f64, seed: u64) -> Vec<f64> {
    let mut r = Rng::new(seed);
    (0..n).map(|_| amp * r.uniform()).collect()
}

/// Pink noise from a fixed seed, its RMS that of [`noise`] at the same `amp` (`synth-osc`'s filter);
/// its peak is a few times higher.
pub fn pink(n: usize, amp: f64, seed: u64) -> Vec<f64> {
    let mut filter = synth_osc::noise::Pink::default();
    noise(n, amp, seed).into_iter().map(|v| filter.filter(v)).collect()
}

/// Two tones, each (Hz, peak), added: for the products a process makes of the two.
pub fn twin(low: (f64, f64), high: (f64, f64), n: usize, rate: u32) -> Vec<f64> {
    let (a, b) = (sine(low.0, low.1, n, rate), sine(high.0, high.1, n, rate));
    a.iter().zip(&b).map(|(a, b)| a + b).collect()
}

/// The CCIF pair, 19 and 20 kHz, each at half of `peak`.
pub fn ccif(peak: f64) -> [(f64, f64); 2] {
    [(19_000.0, 0.5 * peak), (20_000.0, 0.5 * peak)]
}

/// The SMPTE pair, 60 Hz and 7 kHz, four to one, `peak` together.
pub fn smpte(peak: f64) -> [(f64, f64); 2] {
    [(60.0, 0.8 * peak), (7000.0, 0.2 * peak)]
}

/// All of `freqs` at once, equally loud, their phases from `seed` so they don't peak together; the
/// whole scaled to `peak`. Gives the signal and each tone's amplitude.
pub fn multitone(freqs: &[f64], peak: f64, n: usize, rate: u32, seed: u64) -> (Vec<f64>, f64) {
    let mut r = Rng::new(seed);
    let mut x = vec![0.0; n];
    for &hz in freqs {
        let (w, phase) = (TAU * hz / rate as f64, std::f64::consts::PI * r.uniform());
        x.iter_mut().enumerate().for_each(|(k, v)| *v += libm::sin(w * k as f64 + phase));
    }
    let k = peak / crate::measure::peak(&x);
    x.iter_mut().for_each(|v| *v *= k);
    (x, k)
}

/// A tone to draw a process's output against its input by: `lead` samples to settle, faded in over
/// 20 ms, then `n` that begin on a crest. Begun there, the samples going up are the samples coming
/// down at any rate, so a curve with no memory shuts its loop to the arithmetic.
pub fn loop_tone(hz: f64, amp: f64, lead: usize, n: usize, rate: u32) -> Vec<f64> {
    let (w, fade) = (TAU * hz / rate as f64, (0.02 * rate as f64) as usize);
    (0..lead + n)
        .map(|k| {
            let g = if k < fade.min(lead) {
                0.5 - 0.5 * libm::cos(std::f64::consts::PI * k as f64 / fade as f64)
            } else {
                1.0
            };
            g * amp * libm::cos(w * k.abs_diff(lead) as f64)
        })
        .collect()
}

/// `x` through a two-channel process four ways: a name, the left and the right.
pub fn stereo_set(x: &[f64]) -> [(&'static str, Vec<f64>, Vec<f64>); 4] {
    let (x, none) = (x.to_vec(), vec![0.0; x.len()]);
    let turned = x.iter().map(|v| -v).collect();
    [
        ("left only", x.clone(), none.clone()),
        ("right only", none, x.clone()),
        ("both", x.clone(), x.clone()),
        ("antiphase", x, turned),
    ]
}

/// The fewest samples, `least` or more, that hold whole cycles of `hz`, so one bin of a DFT reads it
/// exactly; `None` if a second more than `least` doesn't.
pub fn whole_cycles(hz: f64, rate: u32, least: usize) -> Option<usize> {
    (least.max(1)..=least + rate as usize).find(|&n| {
        let cycles = hz * n as f64 / rate as f64;
        (cycles - cycles.round()).abs() < 1e-9 && cycles > 0.5
    })
}

/// The frequency nearest `hz` whose folded harmonics can be told from its true ones when it's read
/// over `n` samples: whole cycles, their number sharing no factor with `n`, so no two harmonics land
/// on one bin until the `n`th or so. 18 kHz over 9,600 samples at 48 kHz is 18,005 Hz. 2 kHz there
/// folds onto its own harmonics, every one, and would read as clean.
pub fn telling(hz: f64, n: usize, rate: u32) -> f64 {
    fn shared(a: usize, b: usize) -> usize {
        if b == 0 { a } else { shared(b, a % b) }
    }
    let k = (hz * n as f64 / rate as f64).round().max(1.0) as usize;
    let k = (0..n).flat_map(|d| [k + d, k.saturating_sub(d)]).find(|&k| k > 0 && shared(k, n) == 1);
    k.unwrap_or(1) as f64 * rate as f64 / n as f64
}

/// Harmonics of `hz` to 8 kHz under one resonance at `at` Hz, `wide` Hz between its −3 dB points, `amp` at the
/// most. Their phases go by the square of their number, so it isn't one spike a cycle.
pub fn sung(hz: f64, at: f64, wide: f64, amp: f64, n: usize, rate: u32) -> Vec<f64> {
    let top = (8000.0f64.min(0.45 * rate as f64) / hz) as usize;
    let mut x = vec![0.0; n];
    for h in 1..=top {
        let f = h as f64 * hz;
        let off = (f - at) / (0.5 * wide);
        let (a, w) = (1.0 / (1.0 + off * off).sqrt(), std::f64::consts::TAU * f / rate as f64);
        let turn = std::f64::consts::PI * (h * h) as f64 / top as f64;
        x.iter_mut().enumerate().for_each(|(k, v)| *v += a * libm::sin(w * k as f64 + turn));
    }
    let peak = x.iter().fold(0.0f64, |m, v| m.max(v.abs()));
    x.iter_mut().for_each(|v| *v *= amp / peak);
    x
}

/// A fixed-seed generator (SplitMix64): the same numbers on every machine.
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in (−1, 1).
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0
    }
}

/// The torture set (Tape's E12): each a name and a mono signal at `rate`, `secs` long.
pub fn torture(rate: u32, secs: f64) -> Vec<(&'static str, Vec<f64>)> {
    let n = (secs * rate as f64) as usize;
    let square: Vec<f64> =
        (0..n).map(|k| if (k * 200 / rate as usize).is_multiple_of(2) { 1.0 } else { -1.0 }).collect();
    let mut impulses = vec![0.0; n];
    for k in (rate as usize / 10..n).step_by(rate as usize / 7) {
        impulses[k] = if k.is_multiple_of(2) { 1.0 } else { -1.0 };
    }
    let step: Vec<f64> = (0..n).map(|k| if k >= n / 3 { 0.9 } else { 0.0 }).collect();
    let mut spikes = sine(440.0, 0.1, n, rate);
    for (i, k) in (rate as usize / 8..n).step_by(rate as usize / 5).enumerate() {
        spikes[k] = crate::level(6.0 * (1 + i % 4) as f64); // +6 to +24 dBFS
    }
    vec![
        ("full-scale square", square),
        ("full-scale white noise", noise(n, 1.0, 12)),
        ("impulses", impulses),
        ("DC step", step),
        ("0 dBFS 20 kHz sine", sine(20_000.0, 1.0, n, rate)),
        ("isolated float spikes to +24 dBFS", spikes),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_steps_where_it_says_to_the_level_it_says() {
        let (x, at) = levels(1000.0, &[-20.0, -6.0, -40.0], 0.1, 48_000);
        assert_eq!((x.len(), at.clone()), (14_400, vec![0, 4800, 9600]));
        for (from, db) in at.into_iter().zip([-20.0, -6.0, -40.0]) {
            let a = crate::measure::tone(&x, 1000.0, 48_000, from, 4800).0;
            assert!((crate::db(a) - db).abs() < 1e-9);
        }
    }

    #[test]
    fn pink_is_as_loud_as_white_and_a_twin_keeps_to_its_peak() {
        let (w, p) = (noise(1 << 18, 0.5, 3), pink(1 << 18, 0.5, 3));
        let rms = crate::measure::rms;
        assert!(crate::db(rms(&p) / rms(&w)).abs() < 1.0);
        assert_eq!(p, pink(1 << 18, 0.5, 3));
        for [a, b] in [ccif(0.5), smpte(0.5)] {
            assert!((a.1 + b.1 - 0.5).abs() < 1e-15);
            assert!(crate::measure::peak(&twin(a, b, 48_000, 48_000)) <= 0.5);
        }
    }

    #[test]
    fn a_multitones_tones_are_equal_and_at_its_peak() {
        let (x, a) = multitone(&THIRDS, 0.5, 9600, 48_000, 5);
        assert!((crate::measure::peak(&x) - 0.5).abs() < 1e-12);
        // Phases apart: louder than if all 31 peaked together.
        assert!(a > 2.0 * 0.5 / 31.0, "{a}");
        for hz in THIRDS {
            assert!((crate::measure::tone(&x, hz, 48_000, 0, 9600).0 / a - 1.0).abs() < 1e-9, "{hz}");
        }
    }

    #[test]
    fn a_length_holds_whole_cycles_or_there_is_none() {
        assert_eq!(whole_cycles(1000.0, 48_000, 9600), Some(9600));
        assert_eq!(whole_cycles(1000.0, 44_100, 100), Some(441));
        assert_eq!(whole_cycles(997.0, 48_000, 100), Some(48_000));
        assert_eq!(whole_cycles(std::f64::consts::E * 100.0, 48_000, 100), None);
    }

    #[test]
    fn a_telling_tones_folded_harmonics_miss_its_own() {
        for rate in [44_100, 48_000, 96_000] {
            let n = rate as usize / 5;
            for hz in [2000.0, 5000.0, 12_000.0, 18_000.0, 20_000.0] {
                let t = telling(hz, n, rate);
                assert!((t - hz).abs() <= 25.0, "{hz} at {rate}: {t}");
                let k = (t * n as f64 / rate as f64).round() as usize;
                let own: Vec<usize> = (1..).map(|m| m * k).take_while(|b| 2 * b < n).collect();
                for m in own.len() + 1..200 {
                    let (up, down) = (m * k % n, n - m * k % n);
                    assert!(!own.contains(&up.min(down)), "{hz} at {rate}: harmonic {m}");
                }
            }
        }
    }

    #[test]
    fn the_stereo_set_is_its_names() {
        let [l, r, both, anti] = stereo_set(&[0.5, -0.25]);
        assert_eq!((l.1[0], l.2[0], r.1[0], r.2[0]), (0.5, 0.0, 0.0, 0.5));
        assert_eq!((both.1 == both.2, anti.1[1], anti.2[1]), (true, -0.25, 0.25));
    }
}
