//! What's read off a finished sound that takes another crate to read: a note's pitch, and the level
//! between two frequencies (`../dexter-family/BRIEF-assay-prints.md`, its step P1, 2026-12-23). The rest is
//! `analyze_testkit::measure`'s and `analyze-loudness`'. One channel each, or a stretch of one. The
//! self-test holds them to known answers.

use analyze_bands::{Layout, analyze};
use analyze_testkit::measure::lateness;
use core_units::gain_to_db;

/// The lowest note looked for, Hz: under a bass's E.
const LOWEST_HZ: f64 = 40.0;
/// The highest: over a piano's top. Further up a period is a few samples, and is read tens of cents out.
const HIGHEST_HZ: f64 = 5000.0;
/// The least sure a pitch may be, and the most of the stretch it may be missing from. 0.85 is where
/// `analyze-pitch` itself takes a period without looking further; both are starting figures.
const CLEAR: f64 = 0.85;
const VOICED: f64 = 0.9;

/// The pitch of a stretch, Hz: the middle one, if it moves. In words, why there isn't one.
pub(crate) fn pitch(x: &[f64], rate: u32) -> Result<f64, String> {
    if (x.len() as f64) < 2.0 * rate as f64 / LOWEST_HZ + 1.0 {
        return Err(format!("a pitch needs {:.0} ms", 2000.0 / LOWEST_HZ));
    }
    // Looked for up to Nyquist, or a tone over the top would be read an octave or more down, and sure of it.
    match analyze_pitch::estimate(x, rate, LOWEST_HZ, rate as f64 / 2.0) {
        Some(e) if e.hz > HIGHEST_HZ => Err(format!("a pitch over {HIGHEST_HZ} Hz isn't read")),
        Some(e) if e.clarity >= CLEAR && e.voiced >= VOICED => Ok(e.hz),
        Some(e) => Err(format!(
            "no clear pitch: {:.1} Hz, {:.2} sure, in {:.0}% of it",
            e.hz,
            e.clarity,
            100.0 * e.voiced
        )),
        None => Err("no pitch".into()),
    }
}

/// The level of a stretch between two frequencies, dBFS as a sine's: its power through the stretch, by
/// windows that lie wholly in it. A tone within 50 Hz of either edge is partly on both sides of it.
pub(crate) fn band(x: &[f64], rate: u32, low: f64, high: f64) -> Result<f64, String> {
    let layout = Layout::erb(rate, 1, low, high)?;
    let (half, hop) = (layout.window() / 2, layout.hop());
    let powers = analyze(x, &layout);
    let first = half.div_ceil(hop);
    let whole = first..(x.len().saturating_sub(half) / hop + 1).min(powers.len());
    if whole.is_empty() {
        return Err(format!("a band needs {:.0} ms", 1000.0 * (first * hop + half) as f64 / rate as f64));
    }
    let n = whole.len() as f64;
    let mean = powers[whole].iter().map(|p| *p as f64).sum::<f64>() / n;
    Ok(gain_to_db((2.0 * mean).sqrt()))
}

/// How much of each is laid over the other to find how late one is: 87 s at 48 kHz.
const LAID: usize = 1 << 22;
/// The least two sounds may have in common there, 0 to 1. A starting figure.
const ALIKE: f64 = 0.1;

/// The most a print may be late by, or early, and be found so, seconds: a sound that repeats fits over itself
/// anywhere, and a print lines up at its first sample, or close to it.
const NEAR_SECS: f64 = 1.0;

/// How a print lies over the sound that went in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Laid {
    /// How many samples later the print is.
    pub late: i64,
    /// What they have in common there, −1 to 1: under 0, one is upside down. `None` where `late` was said.
    pub alike: Option<f64>,
}

/// Where `print` fits over `went_in` best, whole samples, by the stretch where what went in is loudest.
pub(crate) fn laid(went_in: &[f64], print: &[f64], rate: u32) -> Result<Laid, String> {
    let both = went_in.len().min(print.len());
    let power = |s: usize| went_in[s..(s + LAID).min(both)].iter().map(|v| v * v).sum::<f64>();
    let at = (0..both).step_by(LAID).max_by(|a, b| power(*a).total_cmp(&power(*b))).unwrap_or(0);
    let cut = |x: &[f64]| -> Vec<f64> { x[at.min(x.len())..(at + LAID).min(x.len())].to_vec() };
    let (a, b) = (cut(went_in), cut(print));
    let late = lateness(&a, &b).ok_or("one of the two is silent, so there's no laying one over the other")?;
    let (from, to) = ((-late).max(0), (b.len() as i64 - late).min(a.len() as i64));
    let a = &a[from as usize..to as usize];
    let b = &b[(from + late) as usize..][..a.len()];
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let alike = dot(a, b) / (dot(a, a) * dot(b, b)).sqrt();
    if alike.abs() >= ALIKE && late.unsigned_abs() as f64 <= NEAR_SECS * rate as f64 {
        return Ok(Laid { late, alike: Some(alike) });
    }
    Err(format!(
        "it can't be laid over what went in: they've {:.0}% in common at the best, {late} samples late. If it's \
         the right file, say late_samples in [print], 0 if it isn't late",
        100.0 * alike.abs()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use analyze_testkit::signal::{noise, sine};

    #[test]
    fn what_has_no_pitch_isnt_given_one() {
        let r = 48_000;
        for (what, x) in [
            ("hiss", noise(24_000, 0.5, 3)),
            ("silence", vec![0.0; 24_000]),
            ("too short", sine(440.0, 0.5, 2_000, r)),
            ("too low", sine(25.0, 0.5, 24_000, r)),
            ("a note, then nothing", [sine(440.0, 0.5, 14_000, r), vec![0.0; 10_000]].concat()),
            ("as much hiss as note", {
                let hiss = noise(24_000, 0.5, 3);
                sine(440.0, 0.4, 24_000, r).iter().zip(hiss).map(|(a, b)| a + b).collect()
            }),
        ] {
            let got = pitch(&x, r);
            assert!(got.is_err(), "{what}: {got:?}");
        }
        // As high as it goes; and what's higher is refused, not read an octave down.
        for (r, hz) in [(44_100, 4186.0), (48_000, 4186.0), (96_000, 4900.0)] {
            let got = pitch(&sine(hz, 0.5, r as usize / 2, r), r).unwrap();
            assert!((1200.0 * (got / hz).log2()).abs() < 5.0, "{hz}: {got}");
        }
        for hz in [5200.0, 9000.0, 13_000.0, 17_000.0, 20_000.0, 23_000.0] {
            let got = pitch(&sine(hz, 0.5, 24_000, r), r);
            assert!(got.is_err(), "{hz}: {got:?}");
        }
    }

    #[test]
    fn a_band_is_refused_where_it_cant_be_read() {
        let x = sine(1000.0, 0.5, 2463, 48_000);
        assert!(band(&x, 48_000, 500.0, 2000.0).unwrap_err().contains("51 ms"));
        assert!(band(&x, 22_050, 500.0, 2000.0).is_err());
        // Cut out of a longer tone, a stretch reads what the tone does.
        let x = sine(1000.0, 0.5, 48_000, 48_000);
        for n in [2464, 5000, 48_000] {
            let got = band(&x[..n], 48_000, 500.0, 2000.0).unwrap();
            assert!((got - gain_to_db(0.5)).abs() < 0.01, "{n}: {got}");
        }
    }
}
