//! Impulse responses made by code, what each does to a sound known beforehand. Written for loot
//! (2026-12-16; its brief, "The test sounds").

use crate::signal::Rng;

/// Echoes alone, each so many frames late and so loud: an impulse through it lands on those
/// frames and no others.
pub fn taps(at: &[(usize, f64)]) -> Vec<f64> {
    let mut x = vec![0.0; at.iter().map(|(k, _)| k + 1).max().unwrap_or(0)];
    for (k, g) in at {
        x[*k] += g;
    }
    x
}

/// Noise dying 60 dB in `rt` seconds, as long as `secs`, at `amp` where it starts. Gone round
/// every `t` seconds, its rounds pile up, and as noise they add as powers: [`gain_round`].
pub fn dying(rt: f64, secs: f64, amp: f64, rate: u32, seed: u64) -> Vec<f64> {
    let mut r = Rng::new(seed);
    (0..(secs * rate as f64) as usize)
        .map(|k| amp * r.uniform() * libm::pow(10.0, -3.0 * k as f64 / (rt * rate as f64)))
        .collect()
}

/// How much louder, in dB, a settled round of [`dying`] is than its first, going round every `t`
/// seconds: each round adds what's left of the one before, `10^(−6t/rt)` of its power.
pub fn gain_round(rt: f64, t: f64) -> f64 {
    -10.0 * libm::log10(1.0 - libm::pow(10.0, -6.0 * t / rt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_are_where_theyre_put() {
        let x = taps(&[(0, 1.0), (500, -0.25)]);
        assert_eq!((x.len(), x[0], x[500]), (501, 1.0, -0.25));
        assert_eq!(x.iter().filter(|v| **v != 0.0).count(), 2);
        assert!(taps(&[]).is_empty());
    }

    #[test]
    fn it_dies_at_its_rate_and_gone_round_gains_as_worked_out() {
        let rate = 48_000;
        let x = dying(2.0, 4.0, 0.5, rate, 3);
        let power = |x: &[f64]| x.iter().map(|v| v * v).sum::<f64>() / x.len() as f64;
        let fall = 10.0 * (power(&x[48_000..52_800]) / power(&x[..4800])).log10();
        assert!((fall + 30.0).abs() < 0.5, "{fall}");
        // Every 0.25 s, summed by hand.
        let n = rate as usize / 4;
        let round: Vec<f64> = (0..n).map(|k| x[k..].iter().step_by(n).sum()).collect();
        let gain = 10.0 * (power(&round) / power(&x[..n])).log10();
        let want = gain_round(2.0, 0.25);
        assert!((gain - want).abs() < 0.2 && want > 0.8, "{gain} for {want}");
    }
}
