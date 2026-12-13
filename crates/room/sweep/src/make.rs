//! The room's IR made from a recording of the sweeps: every sweep found by matching it, takes
//! told apart by their spacing, the clocks' difference measured from it, each sweep deconvolved
//! by the sweep as the recorder heard it, and the take's sweeps that agree averaged.
//!
//! The IR is kept uncut, at its level against the sweep (a path that passes the sweep as it was
//! played is an impulse of 1, within the band). Where it starts, where it meets its noise and
//! how far over it its peak is are numbers beside it, and the cut is made on the way out
//! ([`Take::trimmed`]; Warren, 2026-11-09: nothing of the room thrown away).

use realfft::RealFftPlanner;

use crate::deconvolve::Inverse;
use crate::slices;
use crate::sweep::{F1, F2, Plan, Sweep, rise};

/// How a recording's channels are heard.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mics {
    /// The first channel.
    Mono,
    /// The first two, left and right.
    Stereo,
    /// The first two, the middle and the side (its front lobe to the left), decoded to left and
    /// right at a width: L = M + w·S, R = M − w·S.
    Ms(f64),
}

/// A sweep found in a recording.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Its number in its take, from 1.
    pub number: u32,
    /// Where it starts, seconds into the recording.
    pub at: f64,
    /// How far its IR is from the others', dB (their difference's energy over theirs); none
    /// when it's alone.
    pub off: Option<f64>,
    /// Whether it's in the IR at all.
    pub used: bool,
    /// The share of the band's slices of it left out of the IR, 0 to 1 ([`crate::slices`]): 1
    /// when the whole sweep is.
    pub share: f64,
    /// Where something of it was left out, seconds into the recording, from and to.
    pub spoiled: Vec<(f64, f64)>,
}

/// A take: the sweeps played once through, the mics in one place, and the IR made from them.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub sweeps: Vec<Found>,
    /// The phone's clock against the recorder's, parts in a million (+: the phone ran fast);
    /// none with one sweep, which can't say.
    pub ppm: Option<f64>,
    /// The recording's rate, and so the IR's, Hz.
    pub rate: u32,
    pub mics: Mics,
    /// The sweeps used, averaged, uncut, each channel as the mics heard it (M and S, before
    /// they're decoded), at its level against the sweep. It starts [`Take::pre`] frames before
    /// the loudest arrival and runs to nine tenths of the gap. [`Take::ir`] is it decoded.
    pub heard: Vec<Vec<f64>>,
    /// Where the loudest arrival is, frames into [`Take::heard`], give or take a millisecond:
    /// a recorder that isn't played from the same clock gives no truer time.
    pub pre: usize,
    /// Where the IR's sound starts: its first frame within 20 dB of its peak.
    pub onset: usize,
    /// Where its decay meets its noise (after Lundeby).
    pub cut: usize,
    /// The IR's peak over its noise, dB.
    pub range: f64,
    /// How far under one sweep's noise the IR's is, dB, read from the end of the window, where
    /// the room has rung out: 3 dB for each doubling of the sweeps in a steady noise. None with
    /// one sweep, and not to be trusted where the room still rings there.
    pub quieter: Option<f64>,
}

/// A take's IR cut and set to a level, to be played: [`Take::trimmed`].
#[derive(Clone, Debug, PartialEq)]
pub struct Trimmed {
    pub ir: Vec<Vec<f32>>,
    /// The first of [`Take::ir`]'s frames in it, and the one after the last.
    pub from: usize,
    pub to: usize,
    /// What it was turned by to peak at [`TRIM_PEAK_DB`], dB.
    pub gain: f64,
}

/// `heard` as it's listened to: M and S decoded to left and right at the width, the rest as
/// they are.
fn decode(mics: Mics, heard: &[Vec<f64>]) -> Vec<Vec<f64>> {
    match mics {
        Mics::Ms(w) => {
            let (m, s) = (&heard[0], &heard[1]);
            vec![
                m.iter().zip(s).map(|(m, s)| m + w * s).collect(),
                m.iter().zip(s).map(|(m, s)| m - w * s).collect(),
            ]
        }
        Mics::Mono | Mics::Stereo => heard.to_vec(),
    }
}

/// What a trim keeps of `ir`: from 1 ms before the onset to the cut, 2 ms at least.
fn kept(ir: &[Vec<f64>], rate: u32, onset: usize, cut: usize) -> (usize, usize) {
    let ms = (rate / 1000) as usize;
    let from = onset.saturating_sub(ms);
    (from, cut.max(from + 2 * ms).min(ir[0].len()))
}

/// The loudest sample of `ir` from `from` to `to`.
fn loudest(ir: &[Vec<f64>], from: usize, to: usize) -> f64 {
    ir.iter().flat_map(|c| c[from..to].iter()).fold(0.0f64, |m, v| m.max(v.abs()))
}

impl Take {
    /// The IR, uncut, at its level against the sweep, M-S decoded.
    pub fn ir(&self) -> Vec<Vec<f64>> {
        decode(self.mics, &self.heard)
    }

    /// The IR cut from 1 ms before its onset to where it meets its noise, faded in over that
    /// millisecond and out over a tenth of itself (50 ms at most), and turned to peak at
    /// [`TRIM_PEAK_DB`]. The take is left as it was.
    pub fn trimmed(&self) -> Trimmed {
        let ir = self.ir();
        let (from, to) = kept(&ir, self.rate, self.onset, self.cut);
        let ms = (self.rate / 1000) as usize;
        let fade_out = ((to - from) / 10).clamp(1, 50 * ms);
        let gain = core_units::db_to_gain(TRIM_PEAK_DB) / loudest(&ir, from, to);
        let cut = ir
            .iter()
            .map(|c| {
                (from..to)
                    .map(|i| {
                        let into = (i - from) as f64 / ms.max(1) as f64;
                        let left = (to - i) as f64 / fade_out as f64;
                        (c[i] * gain * rise(into, 1.0) * rise(left, 1.0)) as f32
                    })
                    .collect()
            })
            .collect();
        Trimmed { ir: cut, from, to, gain: core_units::gain_to_db(gain) }
    }
}

/// A trimmed IR's peak, dBFS.
pub const TRIM_PEAK_DB: f64 = -3.0;
/// A sweep with more than this share of the band's slices spoiled is left out whole.
const WHOLE: f64 = 0.2;
/// The clocks may differ by this much at most, parts in a million.
const MAX_PPM: f64 = 1000.0;
const NOT_A_SWEEP: &str = "no sweep found: is it the sweep that was played, and was it loud enough?";
/// The most that's kept before the arrival in each sweep's window, seconds. The band's low
/// edge rings both ways for a while, and what's cut off here is cut out of the IR's lowest
/// octave.
pub const PRE: f64 = 0.25;

/// What's kept before the arrival for this plan, seconds: [`PRE`], or half the second
/// harmonic's lead where a short sweep brings the distortion closer than that.
pub fn lead(plan: &Plan) -> f64 {
    PRE.min(0.5 * harmonic_lead(plan, 2))
}

/// How long before the response the distortion's harmonic `n` comes out of the deconvolution,
/// seconds: `L·ln n`. A room still ringing that long after a sound has its harmonic's tail
/// lying on the IR's start.
pub fn harmonic_lead(plan: &Plan, n: u32) -> f64 {
    Sweep { secs: plan.secs, top: F2 }.l() * (n as f64).ln()
}

/// The FFT's size for `n` samples.
fn size(n: usize) -> usize {
    n.next_power_of_two().max(2)
}

/// The sweep as the recorder heard it: `len` samples at `rate`, the phone's clock `r` times the
/// recorder's, starting `shift` samples in.
fn heard(plan: &Plan, rate: f64, r: f64, shift: f64, len: usize) -> Vec<f64> {
    (0..len).map(|n| plan.sweep((n as f64 - shift) * r / rate)).collect()
}

/// A peak in the match: the frame, finer than a frame, and its height.
#[derive(Clone, Copy, Debug)]
struct Peak {
    at: f64,
    height: f64,
}

/// Every sweep in `y`: the recording matched against the sweep, a millisecond's loudest at a
/// time, the peaks well above the rest at least most of a sweep apart. Each peak is where its
/// sweep's loudest arrival comes, `len` frames after the sweep starts.
fn peaks(y: &[f32], rate: f64, plan: &Plan, planner: &mut RealFftPlanner<f64>) -> (Vec<Peak>, usize) {
    let len = (plan.secs * rate).ceil() as usize + 1;
    // The inverse, made causal: the match peaks `len` frames after a sweep starts.
    let nk = size(2 * len);
    let kt = Inverse::new(&heard(plan, rate, 1.0, 0.0, len), nk, rate, planner).kernel();
    let m = len + (0.05 * rate) as usize;
    let kernel: Vec<f64> = (0..m).map(|j| kt[(j + nk - len) % nk] / nk as f64).collect();
    // Overlap-save.
    let nf = size(4 * m);
    let hop = nf - m + 1;
    let fwd = planner.plan_fft_forward(nf);
    let inv = planner.plan_fft_inverse(nf);
    let mut kf = fwd.make_output_vec();
    let mut t = vec![0.0; nf];
    t[..m].copy_from_slice(&kernel);
    fwd.process(&mut t, &mut kf).expect("fft sizes");
    let bin = ((rate / 1000.0) as usize).max(1);
    let total = y.len() + m;
    let mut best: Vec<(f64, f64)> = vec![(0.0, 0.0); total.div_ceil(bin)];
    let mut spec = fwd.make_output_vec();
    let mut out = vec![0.0; nf];
    let mut b = 0;
    while b < total {
        for (i, v) in t.iter_mut().enumerate() {
            let at = b as i64 - (m as i64 - 1) + i as i64;
            *v = if at >= 0 && (at as usize) < y.len() { y[at as usize] as f64 } else { 0.0 };
        }
        fwd.process(&mut t, &mut spec).expect("fft sizes");
        for (s, kv) in spec.iter_mut().zip(&kf) {
            *s *= kv / nf as f64;
        }
        spec[0].im = 0.0;
        if let Some(l) = spec.last_mut() {
            l.im = 0.0;
        }
        inv.process(&mut spec, &mut out).expect("fft sizes");
        for i in (m - 1)..nf {
            let at = b + i - (m - 1);
            if at >= total {
                break;
            }
            let v = out[i].abs();
            let slot = &mut best[at / bin];
            if v > slot.0 {
                // Finer than a frame: a parabola through it and its neighbours.
                let (a, c) = (out[i - 1].abs(), if i + 1 < nf { out[i + 1].abs() } else { v });
                let d = a - 2.0 * v + c;
                let frac = if d < 0.0 { (0.5 * (a - c) / d).clamp(-0.5, 0.5) } else { 0.0 };
                *slot = (v, at as f64 + frac);
            }
        }
        b += hop;
    }
    // Well above the rest: within 40 dB of the loudest, and 30 times the middling millisecond.
    let mut heights: Vec<f64> = best.iter().map(|b| b.0).collect();
    heights.sort_by(f64::total_cmp);
    let middling = heights[heights.len() / 2];
    let loudest = *heights.last().unwrap_or(&0.0);
    let floor = (loudest * 0.01).max(middling * 30.0);
    let mut by_height: Vec<Peak> =
        best.iter().filter(|b| b.0 > floor && b.0 > 0.0).map(|b| Peak { at: b.1, height: b.0 }).collect();
    by_height.sort_by(|a, b| b.height.total_cmp(&a.height));
    let apart = 0.6 * plan.secs * rate;
    let mut kept: Vec<Peak> = vec![];
    for p in by_height {
        if kept.iter().all(|q| (q.at - p.at).abs() > apart) {
            kept.push(p);
        }
    }
    kept.sort_by(|a, b| a.at.total_cmp(&b.at));
    (kept, len)
}

/// The peaks told into takes: evenly spaced a sweep's period apart (give or take the clocks),
/// a sweep missing here and there; a break in the spacing starts another. Each peak with its
/// number in its take, from 0.
fn takes(peaks: &[Peak], rate: f64, plan: &Plan) -> Vec<Vec<(u32, Peak)>> {
    let period = plan.period() * rate;
    let mut out: Vec<Vec<(u32, Peak)>> = vec![];
    for p in peaks {
        if let Some(take) = out.last_mut() {
            let first = take[0].1.at;
            let d = p.at - first;
            let k = (d / period).round();
            let slack = (MAX_PPM * 1e-6 * d).max(0.002 * rate);
            if k >= 1.0
                && k < plan.count as f64
                && (d - k * period).abs() < slack
                && take.last().unwrap().0 < k as u32
            {
                take.push((k as u32, *p));
                continue;
            }
        }
        out.push(vec![(0, *p)]);
    }
    out
}

/// Whether what's in `y` from `start` (frames) is this sweep, heard at the phone's clock `r`
/// times the recorder's: halfway through, seven tenths and nine tenths, most of what's there
/// is near the frequency the sweep has reached by then. Two of the three will do.
fn sweep_heard(
    y: &[f32],
    fs: f64,
    start: f64,
    plan: &Plan,
    r: f64,
    planner: &mut RealFftPlanner<f64>,
) -> bool {
    let n = size((0.04 * fs) as usize);
    let fwd = planner.plan_fft_forward(n);
    let hann: Vec<f64> =
        (0..n).map(|i| 0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()).collect();
    let near = [0.5, 0.7, 0.9]
        .iter()
        .filter(|&&frac| {
            let hz = F1 * (F2 / F1).powf(frac);
            let mid = start + frac * plan.secs * fs / r;
            let from = mid as i64 - n as i64 / 2;
            if from < 0 || from as usize + n > y.len() {
                return false;
            }
            let mut t: Vec<f64> = (0..n).map(|i| y[from as usize + i] as f64 * hann[i]).collect();
            let mut spec = fwd.make_output_vec();
            fwd.process(&mut t, &mut spec).expect("fft sizes");
            let bin = fs / n as f64;
            let (lo, hi) = (hz / 1.25, hz * 1.25);
            let (mut there, mut all) = (0.0, 0.0);
            for (k, v) in spec.iter().enumerate().skip(1) {
                let p = v.norm_sqr();
                all += p;
                if (lo..=hi).contains(&(k as f64 * bin)) {
                    there += p;
                }
            }
            all > 0.0 && there / all > 0.5
        })
        .count();
    near >= 2
}

/// A least-squares line through `(x, y)`: its value at 0, and its slope.
fn fit(x: &[f64], y: &[f64]) -> (f64, f64) {
    let n = x.len() as f64;
    let (mx, my) = (x.iter().sum::<f64>() / n, y.iter().sum::<f64>() / n);
    let sxx: f64 = x.iter().map(|v| (v - mx).powi(2)).sum();
    let sxy: f64 = x.iter().zip(y).map(|(u, v)| (u - mx) * (v - my)).sum();
    let b = sxy / sxx;
    (my - b * mx, b)
}

/// How much later `a` is than `b`, frames, to a fraction: their cross-correlation, worked out a
/// 32nd of a frame apart, its peak within four frames.
fn lag(a: &[f64], b: &[f64], planner: &mut RealFftPlanner<f64>) -> f64 {
    const UP: usize = 32;
    let n = size(2 * a.len().max(b.len()));
    let fwd = planner.plan_fft_forward(n);
    let spec = |x: &[f64]| {
        let mut t = vec![0.0; n];
        t[..x.len()].copy_from_slice(x);
        let mut s = fwd.make_output_vec();
        fwd.process(&mut t, &mut s).expect("fft sizes");
        s
    };
    let (sa, sb) = (spec(a), spec(b));
    let inv = planner.plan_fft_inverse(n * UP);
    let mut up = inv.make_input_vec();
    for (k, (x, y)) in sa.iter().zip(&sb).enumerate() {
        up[k] = x * y.conj() * if k == n / 2 { 0.5 } else { 1.0 };
    }
    let mut t = vec![0.0; n * UP];
    inv.process(&mut up, &mut t).expect("fft sizes");
    let at = |i: i64| t[i.rem_euclid((n * UP) as i64) as usize];
    let reach = 4 * UP as i64;
    let best = (-reach..=reach).max_by(|x, y| at(*x).total_cmp(&at(*y))).unwrap_or(0);
    let (l, m, r) = (at(best - 1), at(best), at(best + 1));
    let d = l - 2.0 * m + r;
    let frac = if d < 0.0 { (0.5 * (l - r) / d).clamp(-0.5, 0.5) } else { 0.0 };
    (best as f64 + frac) / UP as f64
}

/// The IRs in a recording (`channels` at `rate`) of the sweep `plan` describes: one for each
/// take. None found: an error saying so.
pub fn make(channels: &[Vec<f32>], rate: u32, plan: &Plan, mics: Mics) -> Result<Vec<Take>, String> {
    let fs = rate as f64;
    let want = match mics {
        Mics::Mono => 1,
        Mics::Stereo | Mics::Ms(_) => 2,
    };
    if channels.len() < want {
        return Err(format!(
            "{} channel{}: {} needs {want}",
            channels.len(),
            if channels.len() == 1 { "" } else { "s" },
            name(mics)
        ));
    }
    if (rate as f64) < 2.0 * F2 * 1.05 {
        return Err(format!("{rate} Hz: too low for a sweep to {} kHz", F2 / 1000.0));
    }
    let mut planner = RealFftPlanner::<f64>::new();
    let (found, len) = peaks(&channels[0], fs, plan, &mut planner);
    // A run that isn't the sweep is passed over; none that is, an error.
    let mut out = vec![];
    for g in takes(&found, fs, plan) {
        match take(channels, fs, plan, mics, &g, len, &mut planner) {
            Ok(t) => out.push(t),
            Err(e) if e == NOT_A_SWEEP => {}
            Err(e) => return Err(e),
        }
    }
    if out.is_empty() {
        return Err(NOT_A_SWEEP.into());
    }
    Ok(out)
}

fn name(m: Mics) -> &'static str {
    match m {
        Mics::Mono => "mono",
        Mics::Stereo => "stereo",
        Mics::Ms(_) => "M-S",
    }
}

/// One take's IR.
fn take(
    channels: &[Vec<f32>],
    fs: f64,
    plan: &Plan,
    mics: Mics,
    g: &[(u32, Peak)],
    len: usize,
    planner: &mut RealFftPlanner<f64>,
) -> Result<Take, String> {
    let period = plan.period() * fs;
    let used_channels = match mics {
        Mics::Mono => 1,
        _ => 2,
    };
    let pre = (lead(plan) * fs) as usize;
    let ks: Vec<f64> = g.iter().map(|(k, _)| *k as f64).collect();
    // Where each sweep starts, fitted from its number: first from the match's peaks; then again
    // from each sweep's IR against the first's, finer (the match's peaks are blurred while the
    // clocks' difference isn't yet taken out).
    let mut starts: Vec<f64> = g.iter().map(|(_, p)| p.at - len as f64).collect();
    let mut irs: Vec<Vec<Vec<f64>>> = vec![];
    let mut fitted = (starts[0], period);
    let (mut r, mut win) = (1.0, 0);
    for pass in 0..2 {
        fitted = if g.len() >= 2 { fit(&ks, &starts) } else { (starts[0], period) };
        let (a, b) = fitted;
        // The phone's clock over the recorder's.
        r = period / b;
        if g.len() >= 2 && ((r - 1.0) * 1e6).abs() > MAX_PPM {
            return Err(format!("the clocks differ by {:.0} ppm: not this sweep?", (r - 1.0) * 1e6));
        }
        let lr = (len as f64 / r).ceil() as usize + 2;
        let tail = (plan.gap * fs / r * 0.9) as usize;
        win = pre + tail;
        let n = size(pre + lr + tail + lr);
        // Each sweep's IR, each channel, `win` frames from `pre` before its arrival.
        irs.clear();
        for k in &ks {
            let z = a + b * k;
            let whole = z.floor();
            let start = whole as i64 - pre as i64;
            let inverse = Inverse::new(&heard(plan, fs, r, z - whole, lr), n, fs, planner);
            let mut chans = vec![];
            for c in &channels[..used_channels] {
                let part: Vec<f64> = (0..pre + lr + tail)
                    .map(|i| {
                        let at = start + i as i64;
                        if at >= 0 && (at as usize) < c.len() { c[at as usize] as f64 } else { 0.0 }
                    })
                    .collect();
                let mut ir = inverse.run(&part);
                ir.truncate(win);
                chans.push(ir);
            }
            irs.push(chans);
        }
        if pass == 0 && g.len() >= 2 {
            // Each sweep's IR later than the first's by so much: it started that much later.
            let early = (pre + (0.05 * fs) as usize).min(win);
            starts = ks
                .iter()
                .zip(&irs)
                .map(|(k, ir)| a + b * k + lag(&ir[0][..early], &irs[0][0][..early], planner))
                .collect();
        }
    }
    // It's this sweep if most of the take's sweeps are heard as it.
    let heard_as = ks
        .iter()
        .filter(|k| sweep_heard(&channels[0], fs, fitted.0 + fitted.1 * **k, plan, r, planner))
        .count();
    if 2 * heard_as < ks.len() || heard_as == 0 {
        return Err(NOT_A_SWEEP.into());
    }
    let (a, b) = fitted;
    let ppm = (g.len() >= 2).then_some((r - 1.0) * 1e6);
    // How far each is from the others: from their middle, sample by sample (with two, their
    // mean), so one spoiled sweep doesn't drag the others' measure with it. With three or more,
    // one far further than the rest is left out (a door, a car), keeping two at least.
    let energy = |x: &[Vec<f64>]| x.iter().flatten().map(|v| v * v).sum::<f64>();
    let mean = |which: &[usize]| -> Vec<Vec<f64>> {
        let mut m = vec![vec![0.0; win]; used_channels];
        for &i in which {
            for (mc, ic) in m.iter_mut().zip(&irs[i]) {
                for (a, b) in mc.iter_mut().zip(ic) {
                    *a += b / which.len() as f64;
                }
            }
        }
        m
    };
    let middle: Vec<Vec<f64>> = (0..used_channels)
        .map(|c| {
            let mut v = vec![0.0; irs.len()];
            (0..win)
                .map(|i| {
                    for (x, ir) in v.iter_mut().zip(&irs) {
                        *x = ir[c][i];
                    }
                    v.sort_by(f64::total_cmp);
                    let h = v.len() / 2;
                    if v.len() % 2 == 1 { v[h] } else { (v[h - 1] + v[h]) / 2.0 }
                })
                .collect()
        })
        .collect();
    let off: Vec<Option<f64>> = (0..irs.len())
        .map(|i| {
            if irs.len() < 2 {
                return None;
            }
            let diff: Vec<Vec<f64>> = irs[i]
                .iter()
                .zip(&middle)
                .map(|(a, b)| a.iter().zip(b).map(|(x, y)| x - y).collect())
                .collect();
            Some(core_units::power_to_db(energy(&diff) / energy(&middle).max(1e-300)))
        })
        .collect();
    // With three or more, only a sweep's spoiled slices are left out (`slices.rs`). A sweep
    // spoiled in much of the band is left out whole, and the rest looked at again: what's
    // wrong with it would sway what's usual. With two, neither can be trusted over the other.
    let mut used: Vec<bool> = vec![true; irs.len()];
    let mut share = vec![0.0; irs.len()];
    let mut spoiled: Vec<Vec<(usize, usize)>> = vec![vec![]; irs.len()];
    let mut kept_heard = None;
    while kept_heard.is_none() {
        let which: Vec<usize> = (0..irs.len()).filter(|i| used[*i]).collect();
        if which.len() < 3 {
            kept_heard = Some(mean(&which));
            break;
        }
        let taken: Vec<&Vec<Vec<f64>>> = which.iter().map(|i| &irs[*i]).collect();
        let sweep = heard(plan, fs, r, 0.0, (len as f64 / r).ceil() as usize + 2);
        let cleaned = slices::clean(&taken, &sweep, fs, planner);
        let worst = (0..which.len()).max_by(|a, b| cleaned.share[*a].total_cmp(&cleaned.share[*b]));
        match worst {
            Some(w) if cleaned.share[w] > WHOLE => {
                used[which[w]] = false;
                share[which[w]] = 1.0;
            }
            _ => {
                let mut ir = mean(&which);
                for (c, d) in ir.iter_mut().zip(&cleaned.correction) {
                    for (v, d) in c.iter_mut().zip(d) {
                        *v += d;
                    }
                }
                for (j, i) in which.iter().enumerate() {
                    share[*i] = cleaned.share[j];
                    spoiled[*i] = cleaned.spans[j].clone();
                }
                kept_heard = Some(ir);
            }
        }
    }
    let kept_heard = kept_heard.expect("the loop ends with one");
    // The noise at the end of the window, the room rung out: one sweep's, and the IR's.
    let end = |x: &[Vec<f64>]| x.iter().flat_map(|c| &c[win - win / 10..]).map(|v| v * v).sum::<f64>();
    let ones: f64 = irs.iter().zip(&used).filter(|(_, u)| **u).map(|(ir, _)| end(ir)).sum();
    let count = used.iter().filter(|u| **u).count();
    let quieter = (irs.len() > 1)
        .then(|| core_units::power_to_db((ones / count as f64 / end(&kept_heard).max(1e-300)).max(1e-300)));
    let ir = decode(mics, &kept_heard);
    let sound: Vec<Vec<f32>> = ir.iter().map(|c| c.iter().map(|v| *v as f32).collect()).collect();
    let rate = fs as u32;
    let (onset, cut, range) = room_ir::numbers::span(&sound, rate);
    let (from, to) = kept(&ir, rate, onset, cut);
    if loudest(&ir, from, to) <= 0.0 {
        return Err("a take with nothing in it".into());
    }
    let sweeps = g
        .iter()
        .enumerate()
        .map(|(i, (k, _))| {
            let at = (a + b * *k as f64) / fs;
            // A span is in the sweep's recording's own time, its start `pre` frames before
            // where the loudest arrival's sweep starts.
            let shown = |m: usize| at + (m as f64 - pre as f64) / fs;
            let spoiled = spoiled[i].iter().map(|(from, to)| (shown(*from), shown(*to))).collect();
            Found { number: k + 1, at, off: off[i], used: used[i], share: share[i], spoiled }
        })
        .collect();
    Ok(Take { sweeps, ppm, rate, mics, heard: kept_heard, pre, onset, cut, range, quieter })
}
