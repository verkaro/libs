//! A unit held to its [`Facts`]: what it says of itself for a chain, against what it does
//! (2026-12-23, with `dsp-control`'s `Stage`). A chain takes the latency off, prints the tail and starts
//! a part early by these, so one that's wrong is heard as a shift, a cut or a jump.

use analyze_bench::signal::{MARK_DB, MARK_GAP_SECS, mark};
use analyze_testkit::corpus::speech;
use analyze_testkit::rigs;
use analyze_testkit::signal::{noise, sine};
use dsp_control::{Channels, Facts, Mark, Memory, Stage, TAIL_DB};

use crate::files::find_mark;

/// Rounding to 32-bit float, against full scale: 2⁻²⁴.
const TO_FLOAT: f64 = 1.0 / 16_777_216.0;

/// Whether what `make` gives, a unit already set, is what its [`Facts`] say, at `rate`: as many samples
/// late, its tail no longer, what came before its memory of no matter, the sync mark found if it's said to
/// pass, and one channel the same as two alike. `Err` says which isn't so, with what was found.
///
/// The latency is read off the mark, so it's only checked where that passes. Not checked: that it's
/// live-safe, and what its aliasing means.
pub fn facts_hold<S: Stage>(make: impl Fn() -> S, rate: u32) -> Result<(), String> {
    let facts = make().facts();
    let Facts { channels, latency, tail, memory, .. } = facts;
    let second = rate as usize;
    // Every channel that comes of `x`, one after the other in a row of its own.
    let through_from = |at: usize, x: &[f64]| -> Vec<Vec<f64>> {
        let (mut u, mut l) = (make(), x.to_vec());
        u.start_at(at as u64);
        if matches!(channels, Channels::One | Channels::Either) {
            l.chunks_mut(1024).for_each(|b| u.process(b));
            return vec![l];
        }
        let mut r = x.to_vec();
        l.chunks_mut(1024).zip(r.chunks_mut(1024)).for_each(|(l, r)| u.process2(l, r));
        vec![l, r]
    };
    let through = |x: &[f64]| through_from(0, x);

    let loud = noise(second, 1.0, 11);
    if channels == Channels::Either {
        let (mut u, mut l, mut r) = (make(), loud.clone(), loud.clone());
        l.chunks_mut(1024).zip(r.chunks_mut(1024)).for_each(|(l, r)| u.process2(l, r));
        let one = &through(&loud)[0];
        if !rigs::same(one, &l) || !rigs::same(one, &r) {
            return Err("one channel isn't the same as two alike".into());
        }
    }

    // A low tone leaves the most in a high-pass, noise some in anything, and half the rate the most in
    // a half-band.
    let edge: Vec<f64> = (0..second).map(|k| if k % 2 == 0 { 1.0 } else { -1.0 }).collect();
    for (name, sound) in
        [("a low tone", sine(60.0, 1.0, second, rate)), ("noise", loud.clone()), ("half the rate", edge)]
    {
        let mut x = sound;
        x.resize(second + latency + tail + second / 4, 0.0);
        for y in through(&x) {
            let most = y[..second].iter().fold(1.0f64, |m, v| m.max(v.abs()));
            let over = analyze_testkit::level(TAIL_DB) * most;
            let ends = y.iter().rposition(|v| v.abs() > over).map_or(0, |k| k + 1);
            if ends > second + latency + tail {
                let found = ends - second - latency;
                return Err(format!("{name}: a tail of {found} samples, and it says {tail}"));
            }
        }
    }

    // Everything loud before, and a voice after: from the start, and from as far back as it says.
    let back = match memory {
        Memory::None => Some(0),
        Memory::Short(n) => Some(n),
        Memory::FromStart => None,
    };
    if let Some(back) = back {
        let mut x = loud;
        x.extend(speech(120.0, 0.25, (back + second / 2) as f64 / rate as f64, 0.3, rate, 5));
        let (whole, part) = (through(&x), through_from(second, &x[second..]));
        for (whole, part) in whole.iter().zip(&part) {
            let off = |(a, b): (&f64, &f64)| (a - b).abs();
            let worst = whole[second + back..].iter().zip(&part[back..]).map(off).fold(0.0, f64::max);
            let allowed = if back == 0 { 0.0 } else { TO_FLOAT };
            if worst > allowed || worst.is_nan() {
                return Err(format!("a part begun {back} samples early, as it says, is off by {worst:e}"));
            }
        }
    }

    let passes = match facts.mark {
        Mark::Passes => true,
        Mark::Off => false,
        Mark::Above(dbfs) => MARK_DB <= dbfs,
    };
    if passes {
        let played = mark(rate, MARK_DB);
        let mut x = played.clone();
        x.resize(played.len() + (MARK_GAP_SECS * rate as f64) as usize, 0.0);
        for y in through(&x) {
            match find_mark(&y, &played, rate) {
                None => return Err("the sync mark is lost, and it says it passes".into()),
                Some(at) if at.abs_diff(latency) > 1 => {
                    return Err(format!("{at} samples late, and it says {latency}"));
                }
                Some(_) => {}
            }
        }
    }
    Ok(())
}
