//! The room's tail taken out of the anchor: what the room goes on saying after the voice has said it.
//! Multichannel linear prediction, weighted (WPE: Nakatani and others, 2010; Yoshioka and Nakatani, 2012),
//! made into one filter that never changes within a take. Written for moldymike, 2026-12-20 (its
//! `BRIEF-moldymike.md`, step 6), from the textbook form.
//!
//! **What it does.** What every mic heard [`Settings::after`] ago and before that says what the room is still
//! ringing with now. So much of the anchor as can be told from that is tail, and is taken off. What came
//! sooner, the direct sound and the early reflections, can't be told from it, and stays.
//!
//! **It goes after the noise's filter, not before.** It's learned on what a [`Filter`] makes of the anchor,
//! from the mics as they were, and added to it ([`Filter::with`]): one FIR a mic still, and the cancelling
//! under it as it was.
//!
//! **Not in the bass** ([`Settings::from`]). A voice's lowest harmonics hold still long enough to be told
//! from their own past, and are taken for tail: there it makes more than it takes. The noise's filter dries
//! the voice there already.
//!
//! **It never learns from the pauses** either, so they can judge it with the rest. What it would do to the
//! noise it's taught by the room tone.

use crate::matrix::Cholesky;
use crate::{Complex, Filter, Listen, Phrases};
use dsp_stft::Stft;
use realfft::RealFftPlanner;
use std::collections::VecDeque;
use std::ops::Range;

type C = Complex<f64>;

/// A sound of several mics: gives all of it, a piece at a time, every mic's as long, whenever it's asked.
/// A take is gone through three times, and needn't be held as `f64` for it.
pub type Source<'a> = &'a dyn Fn(&mut dyn FnMut(&[Vec<f64>]));

/// The spectra it's worked out on, s.
const FRAME: f64 = 0.064;
const HOP: f64 = 0.016;

/// Times over the take, each with the last one's answer to weigh by. More found nothing more.
const PASSES: usize = 2;

/// What each mic's loaded with, against its own level.
const LOAD: f64 = 1e-3;

/// The least a moment counts as, against the whole take's mean: 60 dB under it.
const LEAST: f64 = 1e-6;

/// How many moments it wants for each thing it has to find.
const ENOUGH: usize = 3;

/// Frames worked through at once.
const BATCH: usize = 256;

/// Where it works, and how far back it looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// What comes sooner than this after the voice is left as it is, s.
    pub after: f64,
    /// How much of the past it goes by, from there back, s.
    pub history: f64,
    /// Hz. Outside these nothing is done.
    pub from: f64,
    pub top: f64,
    /// Mics left out.
    pub without: Vec<usize>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings { after: 0.040, history: 0.160, from: 350.0, top: 8000.0, without: vec![] }
    }
}

/// What's added to the anchor of each mic, to take the tail off it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tail {
    /// A FIR a mic, all as long.
    taps: Vec<Vec<f64>>,
    /// Which tap is time zero. They reach a little ahead, as a frame is longer than [`Settings::after`].
    ahead: usize,
}

/// What's added up in one bin: the mics' past against itself and against the anchor.
#[derive(Clone)]
struct Sums {
    /// The lower half, row by row, its real parts and its imaginary: apart, they add up faster.
    re: Vec<f64>,
    im: Vec<f64>,
    with: Vec<C>,
    weight: f64,
}

impl Sums {
    fn new(n: usize) -> Sums {
        let half = vec![0.0; n * (n + 1) / 2];
        Sums { re: half.clone(), im: half, with: vec![C::default(); n], weight: 0.0 }
    }

    /// One moment: the past `zr + i·zi`, the anchor `y` now, and how much they count.
    fn add(&mut self, zr: &[f64], zi: &[f64], y: C, weight: f64) {
        let mut at = 0;
        for a in 0..zr.len() {
            let (ar, ai) = (zr[a] * weight, zi[a] * weight);
            let (re, im) = (&mut self.re[at..=at + a], &mut self.im[at..=at + a]);
            for (((re, im), br), bi) in re.iter_mut().zip(im).zip(zr).zip(zi) {
                *re += ar * br + ai * bi;
                *im += ai * br - ar * bi;
            }
            self.with[a] += C::new(ar, ai) * y.conj();
            at += a + 1;
        }
        self.weight += weight;
    }
}

/// What a moment's counted by: the floor under what's left of the anchor, by bin, and the last pass's answer
/// if there's been one.
type By<'a> = (&'a [f64], Option<&'a [Vec<C>]>);

/// One frame: the anchor's bins, and the mics' as they were a while ago, `[bin·mics + mic]`.
struct Frame {
    t: usize,
    now: Vec<C>,
    was: Vec<C>,
}

struct Work<'a> {
    stft: Stft,
    late: usize,
    /// Frames of the past it goes by.
    back: usize,
    mics: usize,
    bins: Range<usize>,
    filter: &'a Filter,
}

impl Work<'_> {
    /// How many things there are to find in a bin.
    fn unknowns(&self) -> usize {
        self.back * self.mics
    }

    /// Every whole frame of `sound`, in order.
    fn frames(&self, sound: Source, mut each: impl FnMut(Frame)) {
        let (mut was, mut now) = (Listen::new(&self.stft, self.mics), Listen::new(&self.stft, 1));
        let mut held: VecDeque<(usize, Vec<C>)> = VecDeque::new();
        let pick = |f: &[Vec<C>]| self.bins.clone().flat_map(|k| f.iter().map(move |f| f[k])).collect();
        was.push(&vec![vec![0.0; self.late]; self.mics], |t, f| held.push_back((t, pick(f))));
        let (mut run, mut out) = (self.filter.run(), vec![]);
        // The anchor comes out of the filter later than the mics go in, so the mics' frames wait for it.
        let mut meet = |out: &mut Vec<f64>, held: &mut VecDeque<(usize, Vec<C>)>| {
            now.push(&[&*out], |t, f| {
                let (u, was) = held.pop_front().expect("the mics are ahead");
                assert_eq!(t, u, "in step");
                each(Frame { t, now: pick(f), was });
            });
            out.clear();
        };
        sound(&mut |x| {
            was.push(x, |t, f| held.push_back((t, pick(f))));
            run.push(x, &mut out);
            meet(&mut out, &mut held);
        });
        run.finish(&mut out);
        meet(&mut out, &mut held);
    }

    /// The sums over `sound`'s frames that `counts` says count. With `by`, each counts the less the louder
    /// what's left of the anchor is about then. Without, all alike.
    fn sums(&self, sound: Source, counts: &(dyn Fn(usize) -> bool + Sync), by: Option<By>) -> Vec<Sums> {
        let mut sums = vec![Sums::new(self.unknowns()); self.bins.len()];
        let mut held: Vec<Frame> = Vec::with_capacity(BATCH);
        self.frames(sound, |f| {
            held.push(f);
            if held.len() == BATCH.max(2 * self.back + 2) {
                self.batch(&held, counts, by, &mut sums);
                // The last one wants the one after it, and its past.
                held.drain(..held.len() - 1 - self.back);
            }
        });
        self.batch(&held, counts, by, &mut sums);
        sums
    }

    /// The frames from the first with a whole past, `back` in, to the last but one. Each bin is one thread's
    /// from first to last, so how many there are changes no bit.
    fn batch(
        &self,
        frames: &[Frame],
        counts: &(dyn Fn(usize) -> bool + Sync),
        by: Option<By>,
        sums: &mut [Sums],
    ) {
        let (n, m, long) = (self.unknowns(), self.mics, frames.len());
        if long < self.back + 2 {
            return;
        }
        let one = |i: usize, sums: &mut Sums, zr: &mut Vec<f64>, zi: &mut Vec<f64>| {
            // The newest first, so that a frame's past is the stretch that begins with it.
            let newest = || frames.iter().rev().flat_map(|f| &f.was[i * m..][..m]);
            zr.clear();
            zi.clear();
            zr.extend(newest().map(|v| v.re));
            zi.extend(newest().map(|v| v.im));
            let past = |t: usize| (long - 1 - t) * m..(long - 1 - t) * m + n;
            let left = |t: usize| -> f64 {
                let mut y = frames[t].now[i];
                if let Some((_, Some(g))) = by {
                    let z = zr[past(t)].iter().zip(&zi[past(t)]);
                    y -= g[i].iter().zip(z).map(|(g, (r, i))| g.conj() * C::new(*r, *i)).sum::<C>();
                }
                y.norm_sqr()
            };
            let (mut before, mut now) = (left(self.back - 1), left(self.back));
            for t in self.back..long - 1 {
                let next = left(t + 1);
                if counts(frames[t].t) {
                    let weight = match by {
                        Some((floor, _)) => 1.0 / ((before + now + next) / 3.0 + floor[i]),
                        None => 1.0,
                    };
                    sums.add(&zr[past(t)], &zi[past(t)], frames[t].now[i], weight);
                }
                (before, now) = (now, next);
            }
        };
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let each = sums.len().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            for (c, sums) in sums.chunks_mut(each).enumerate() {
                let one = &one;
                s.spawn(move || {
                    let (mut zr, mut zi) = (vec![], vec![]);
                    for (i, sums) in sums.iter_mut().enumerate() {
                        one(c * each + i, sums, &mut zr, &mut zi);
                    }
                });
            }
        });
    }

    /// How much of each mic's past is in the anchor now, from what the take says and, counted as much again,
    /// the room tone. `level` is each mic's own in this bin: 0 leaves it out.
    fn solve(&self, take: &Sums, tone: &Sums, level: &[f64]) -> Vec<C> {
        let (n, m) = (self.unknowns(), self.mics);
        let size: Vec<f64> = level.iter().map(|p| if *p > 0.0 { 1.0 / p.sqrt() } else { 0.0 }).collect();
        let more = if tone.weight > 0.0 { take.weight / tone.weight } else { 0.0 };
        let mut r = vec![C::default(); n * n];
        let mut at = 0;
        for a in 0..n {
            for b in 0..=a {
                let both = C::new(take.re[at] + more * tone.re[at], take.im[at] + more * tone.im[at]);
                r[a * n + b] = both * (size[a % m] * size[b % m]);
                at += 1;
            }
        }
        let load = LOAD * (0..n).map(|a| r[a * n + a].re).sum::<f64>() / n as f64;
        let with: Vec<C> = (0..n).map(|a| (take.with[a] + tone.with[a] * more) * size[a % m]).collect();
        match Cholesky::new(&r, load) {
            Some(c) => c.solve(&with).iter().enumerate().map(|(a, g)| g * size[a % m]).collect(),
            None => vec![C::default(); n],
        }
    }

    /// Those answers as FIRs: what they'd do to spectra that are then put back together, but for how that
    /// changes from sample to sample within a hop.
    fn taps(&self, g: &[Vec<C>]) -> Tail {
        let (f, hop) = (self.stft.frame(), self.stft.hop());
        // A Hann window against itself, so far apart: what a frame lets through of a filter this long.
        let window: Vec<f64> =
            (0..f).map(|k| 0.5 - 0.5 * libm::cos(std::f64::consts::TAU * k as f64 / f as f64)).collect();
        let all = self.stft.energy();
        let lets: Vec<f64> =
            (0..f).map(|d| window.iter().zip(&window[d..]).map(|(a, b)| a * b).sum::<f64>() / all).collect();
        let inverse = RealFftPlanner::<f64>::new().plan_fft_inverse(f);
        let ahead = f.saturating_sub(self.late);
        let first = ahead + self.late;
        let one = |j: usize| {
            let mut h = vec![0.0; first + (self.back - 1) * hop + f];
            for q in 0..self.back {
                let mut s = inverse.make_input_vec();
                for (k, g) in self.bins.clone().zip(g) {
                    s[k] = -g[q * self.mics + j].conj() / f as f64;
                }
                let mut t = inverse.make_output_vec();
                inverse.process(&mut s, &mut t).expect("sizes from the plan");
                let at = first + q * hop;
                for (i, v) in t.iter().enumerate() {
                    h[at + i] += v * lets[i];
                    if i > 0 {
                        h[at + i - f] += v * lets[f - i];
                    }
                }
            }
            h
        };
        Tail { taps: (0..self.mics).map(one).collect(), ahead }
    }
}

impl Tail {
    /// From a take, every mic of it and the anchor first: what's left to take off after `filter`, which is
    /// the noise's. `tone` is the room tone that filter learned from, and `when` is when somebody's talking:
    /// a frame in a pause, `wait` samples or more after the phrase before, isn't learned from.
    ///
    /// None where there's too little talking to learn from: about 4 s with 8 mics.
    pub fn learn(
        take: Source,
        tone: Source,
        filter: &Filter,
        when: &Phrases,
        wait: usize,
        rate: f64,
        settings: &Settings,
    ) -> Option<Tail> {
        let stft = Stft::seconds(FRAME, HOP, rate);
        let k = |hz: f64| ((hz / stft.hz(1, rate) - 1e-9).ceil() as usize).clamp(1, (stft.frame() - 1) / 2);
        let work = Work {
            bins: k(settings.from)..k(settings.top),
            late: (settings.after * rate).round() as usize,
            back: ((settings.history / HOP).round() as usize).max(1),
            mics: filter.mics(),
            stft,
            filter,
        };
        let (frame, stft) = (work.stft.frame(), &work.stft);
        let counts = |t: usize| !when.resting(stft.start(t), frame, wait);
        if work.bins.is_empty() || when.ranges().is_empty() {
            return None;
        }

        // How loud each mic is, and the anchor, in what counts.
        let (m, bins) = (work.mics, work.bins.len());
        let (mut level, mut anchor, mut frames) = (vec![0.0; bins * m], vec![0.0; bins], 0);
        work.frames(take, |f| {
            if counts(f.t) {
                level.iter_mut().zip(&f.was).for_each(|(s, v)| *s += v.norm_sqr());
                anchor.iter_mut().zip(&f.now).for_each(|(s, v)| *s += v.norm_sqr());
                frames += 1;
            }
        });
        if frames < ENOUGH * work.unknowns() {
            return None;
        }
        for j in settings.without.iter().filter(|j| **j < m) {
            (0..bins).for_each(|i| level[i * m + j] = 0.0);
        }
        // With nothing of the anchor in the take there's nothing to take off it, whatever the room tone had.
        for i in (0..bins).filter(|i| anchor[*i] == 0.0) {
            level[i * m..][..m].fill(0.0);
        }
        // And the noise that's left in it.
        let (mut hush, mut quiet) = (vec![0.0; bins], 0);
        work.frames(tone, |f| {
            hush.iter_mut().zip(&f.now).for_each(|(s, v)| *s += v.norm_sqr());
            quiet += 1;
        });
        let floor: Vec<f64> = (0..bins)
            .map(|i| hush[i] / quiet.max(1) as f64 + LEAST * anchor[i] / frames as f64 + f64::MIN_POSITIVE)
            .collect();

        let still = work.sums(tone, &|_| true, None);
        let mut g: Option<Vec<Vec<C>>> = None;
        for _ in 0..PASSES {
            let said = work.sums(take, &counts, Some((&floor, g.as_deref())));
            let each = said.iter().zip(&still).zip(level.chunks(m));
            g = Some(each.map(|((take, tone), level)| work.solve(take, tone, level)).collect());
        }
        Some(work.taps(&g?))
    }

    /// A FIR a mic, whose outputs are added to the anchor.
    pub fn taps(&self) -> &[Vec<f64>] {
        &self.taps
    }

    /// Which of the taps is time zero.
    pub fn ahead(&self) -> usize {
        self.ahead
    }
}
