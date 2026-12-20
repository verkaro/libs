//! The noise taken out of the anchor, by one filter that never changes within a take.
//!
//! [`Filter::learn`] settles it, bin by bin: the voice from the phrases and the print
//! ([`crate::voice`]), the noise from room tone, and between them [`settle`]. It's then one FIR a mic, a
//! frame long and centred, so nothing it does is later than half a frame or sooner.
//!
//! **What comes out is the anchor with something added:** the noise, upside down. So at no
//! [`share`](Filter::share) at all it's the anchor to the bit, and well away from the bins it's settled in
//! the anchor passes as it was. Being fixed and linear, it can't pump, chatter or make musical noise: it
//! can only change the voice's tone, smear it, or let noise out, and each of those is a number.
//!
//! **A print is checked against the take.** One that doesn't fit it would have the filter push the voice up
//! rather than hold it still, so where the phrases come out louder than they went in it's put aside
//! ([`LOUDER`]).
//!
//! **The room's tail** can come off in the same pass: [`crate::tail`], learned on what this filter makes of a
//! take and put with it ([`Filter::with`]).
//!
//! **Learn from room tone, never from the pauses.** A breath in a pause comes from the mouth, and learned
//! as noise it teaches the filter to cancel the voice.

use crate::reach::power;
use crate::{Complex, Covariance, Print, Settled, Tail, db, settle, voice};
use dsp_stft::Stft;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::ops::Range;
use std::sync::Arc;

/// How much louder the phrases can come out of a bin before its print is put aside, dB. Holding the voice
/// still and taking noise out leaves them no louder, but for a reflection or two it loses: 1.8 at the most in
/// the rooms tried. More says the print is of something else.
pub const LOUDER: f64 = 2.0;

/// Where it works, and how far it goes.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The most stray, dB ([`crate::reach`]). None for no limit.
    pub limit: Option<f64>,
    /// Hz. Outside these the anchor passes.
    pub from: f64,
    pub top: f64,
    /// Mics left out. Never the anchor.
    pub without: Vec<usize>,
}

impl Default for Settings {
    /// `BRIEF-moldymike.md`'s starting figures.
    fn default() -> Settings {
        Settings { limit: Some(5.0), from: 30.0, top: 500.0, without: vec![] }
    }
}

impl Settings {
    /// The bins it's settled in, of `stft`'s.
    pub fn bins(&self, stft: &Stft, rate: f64) -> Range<usize> {
        let step = stft.hz(1, rate);
        // Never the first or the last, which have no phase.
        let from = ((self.from / step).ceil() as usize).max(1);
        // A bin that should be on the edge, and is off it by a rounding, is in.
        let to = ((self.top / step + 1e-9) as usize + 1).min((stft.frame() - 1) / 2 + 1);
        from..to.max(from)
    }
}

/// How one bin was settled.
#[derive(Clone, Debug, PartialEq)]
pub struct Bin {
    pub hz: f64,
    /// None where the anchor passes: it was silent, or there was no voice to hold still.
    pub settled: Option<Settled>,
    /// How far the voice stands over the noise at the anchor, dB, if there were phrases.
    pub over: Option<f64>,
    /// How much of the voice's way to each mic is the print's, 0 to 1. Where it's 0 and `over` is under
    /// [`voice::PRINT_UNDER`], there was no print to lean on and the bin is weak.
    pub print: f64,
    /// The print was put aside here ([`LOUDER`]): it's of another setup, or a mic has moved since, or the
    /// anchor clipped.
    pub misfit: bool,
}

/// One take's filter.
#[derive(Clone)]
pub struct Filter {
    stft: Stft,
    rate: f64,
    mics: usize,
    /// The first of them is this one of the [`Stft`]'s.
    first: usize,
    bins: Vec<Bin>,
    /// By mic, by bin: what's added to the anchor of each. All of them before the frame's window.
    added: Vec<Vec<Complex<f64>>>,
    /// What takes the room's tail off as well, and how much of it.
    tail: Option<(Arc<Tail>, f64)>,
}

impl Filter {
    /// `noise` from room tone, `phrases` from the frames with somebody talking ([`Phrases::speaking`](crate::Phrases::speaking)),
    /// both on `stft`'s spectra with [`Settings::bins`]'s bins or more.
    /// With neither phrases nor a print, the anchor passes.
    pub fn learn(
        noise: &Covariance,
        phrases: Option<&Covariance>,
        print: Option<&Print>,
        stft: &Stft,
        rate: f64,
        settings: &Settings,
    ) -> Filter {
        assert!(!settings.without.contains(&0), "the anchor can't be left out");
        let mics = noise.mics();
        let at = settings.bins(stft, rate);
        let mut added = vec![vec![Complex::new(0.0, 0.0); at.len()]; mics];
        let mut bins = Vec::with_capacity(at.len());
        for (i, k) in at.clone().enumerate() {
            let hz = stft.hz(k, rate);
            let mut r = noise.at(k);
            let said = phrases.map(|p| p.at(k));
            for j in 0..mics {
                // One with nothing in the take can't help, however its room tone was.
                let dead = said.as_ref().is_some_and(|p| p[j * mics + j].re <= 0.0);
                if dead || settings.without.contains(&j) {
                    (0..mics).for_each(|i| {
                        r[i * mics + j] = Complex::new(0.0, 0.0);
                        r[j * mics + i] = Complex::new(0.0, 0.0);
                    });
                }
            }
            let spoken = said.as_ref().and_then(|p| voice::spoken(&r, p));
            let over = spoken.as_ref().map(|s| s.1);
            let (way, mut share) = match (&spoken, print.and_then(|p| p.at(k))) {
                (Some((d, over)), Some(p)) => {
                    let g = voice::belief(*over);
                    (Some(d.iter().zip(p).map(|(d, p)| d * g + p * (1.0 - g)).collect()), 1.0 - g)
                }
                (Some((d, _)), None) => (Some(d.clone()), 0.0),
                (None, Some(p)) => (Some(p.to_vec()), 1.0),
                (None, None) => (None, 0.0),
            };
            let mut settled = way.and_then(|d| settle(&r, &d, settings.limit));
            let mut misfit = false;
            if let (Some(p), Some((d, _)), Some(s)) = (&said, &spoken, &settled)
                && share > 0.0
                && db(power(p, &s.weights) / p[0].re) > LOUDER
            {
                (misfit, share) = (true, 0.0);
                settled = settle(&r, d, settings.limit);
            }
            if let Some(s) = &settled {
                for (j, (added, w)) in added.iter_mut().zip(&s.weights).enumerate() {
                    added[i] = w.conj() - if j == 0 { 1.0 } else { 0.0 };
                }
            }
            bins.push(Bin { hz, settled, over, print: share, misfit });
        }
        Filter { stft: stft.clone(), rate, mics, first: at.start, bins, added, tail: None }
    }

    /// This filter with the room's tail taken off as well, so much of it: 1 is all, and 0 this filter as it
    /// was, to the bit. It takes the place of any tail there was.
    pub fn with(&self, tail: &Arc<Tail>, share: f64) -> Filter {
        assert_eq!(tail.taps().len(), self.mics, "the same mics");
        Filter { tail: (share != 0.0).then(|| (tail.clone(), share)), ..self.clone() }
    }

    pub fn mics(&self) -> usize {
        self.mics
    }

    /// How each bin was settled.
    pub fn bins(&self) -> &[Bin] {
        &self.bins
    }

    /// The reach from `lo` to `hi` Hz, as it was settled: the most there was to take, before the filter
    /// was smoothed to fit its frame. None if the anchor passes throughout.
    pub fn reach(&self, lo: f64, hi: f64) -> Option<f64> {
        let all: Vec<&Settled> =
            self.bins.iter().filter(|b| b.hz >= lo && b.hz < hi).filter_map(|b| b.settled.as_ref()).collect();
        (!all.is_empty()).then(|| crate::reach::over(all))
    }

    /// This filter, so much of it: 0 is the anchor, 1 all of it.
    pub fn share(&self, share: f64) -> Filter {
        let mut f = self.clone();
        f.added.iter_mut().flatten().for_each(|v| *v *= share);
        f.tail = f.tail.map(|(t, s)| (t, s * share)).filter(|(_, s)| *s != 0.0);
        f
    }

    /// The anchor let through as it is from `lo` to `hi` Hz: where the cut isn't worth having.
    pub fn pass(&mut self, lo: f64, hi: f64) {
        for (i, b) in self.bins.iter_mut().enumerate().filter(|(_, b)| b.hz >= lo && b.hz < hi) {
            b.settled = None;
            self.added.iter_mut().for_each(|a| a[i] = Complex::new(0.0, 0.0));
        }
    }

    /// What it makes of each mic in bin `k`, smoothed to fit its frame: what comes out is `Σ gⱼ·xⱼ`. The
    /// cancelling alone, without the tail: that's of what came before, and no one frame holds it.
    pub fn at(&self, k: usize) -> Vec<Complex<f64>> {
        let get = |a: &[Complex<f64>], k: Option<usize>| {
            k.and_then(|k| a.get(k.checked_sub(self.first)?)).copied().unwrap_or_default()
        };
        let mut g: Vec<Complex<f64>> = self
            .added
            .iter()
            .map(|a| get(a, Some(k)) * 0.5 + (get(a, k.checked_sub(1)) + get(a, Some(k + 1))) * 0.25)
            .collect();
        g[0] += 1.0;
        g
    }

    /// The cut it would make from `lo` to `hi` Hz in noise whose covariance is `r`, dB, by the cancelling
    /// alone. None if there's none there.
    pub fn cut(&self, r: &Covariance, lo: f64, hi: f64) -> Option<f64> {
        let (mut before, mut after) = (0.0, 0.0);
        for k in r.bins().filter(|k| (lo..hi).contains(&self.stft.hz(*k, self.rate))) {
            let (r, g) = (r.at(k), self.at(k));
            before += r[0].re;
            after += power(&r, &g.iter().map(|g| g.conj()).collect::<Vec<_>>());
        }
        (before > 0.0 && after > 0.0).then(|| db(before / after))
    }

    /// The FIRs, a mic each, whose outputs are added to the anchor: time zero at [`Filter::centre`], and a
    /// frame long, or longer with a tail.
    pub fn taps(&self) -> Vec<Vec<f64>> {
        let n = self.stft.frame();
        let inverse = RealFftPlanner::<f64>::new().plan_fft_inverse(n);
        let half = n / 2;
        let one = |added: &Vec<Complex<f64>>| -> Vec<f64> {
            let mut f = inverse.make_input_vec();
            f[self.first..self.first + added.len()].copy_from_slice(added);
            let mut t = inverse.make_output_vec();
            inverse.process(&mut f, &mut t).expect("sizes from the plan");
            (0..n)
                .map(|i| {
                    let m = i as f64 - half as f64;
                    let w = 0.5 + 0.5 * libm::cos(std::f64::consts::TAU * m / n as f64);
                    t[(i + n - half) % n] * w / n as f64
                })
                .collect()
        };
        let all: Vec<Vec<f64>> = self.added.iter().map(one).collect();
        let Some((tail, share)) = &self.tail else { return all };
        let centre = self.centre();
        let long = centre + (n - half).max(tail.taps()[0].len() - tail.ahead());
        all.iter()
            .zip(tail.taps())
            .map(|(a, b)| {
                let mut h = vec![0.0; long];
                h[centre - half..][..n].copy_from_slice(a);
                h[centre - tail.ahead()..].iter_mut().zip(b).for_each(|(h, b)| *h += b * share);
                h
            })
            .collect()
    }

    /// How far ahead a tap can reach, in samples: half a frame, or more with a tail that does.
    pub fn centre(&self) -> usize {
        (self.stft.frame() / 2).max(self.tail.as_ref().map_or(0, |(t, _)| t.ahead()))
    }

    /// Ready to be given a take, a piece at a time.
    pub fn run(&self) -> Run {
        let idle = self.tail.is_none() && self.added.iter().flatten().all(|v| v.norm_sqr() == 0.0);
        let all = if idle { vec![] } else { self.taps() };
        let taps = all.first().map_or(self.stft.frame(), Vec::len);
        let size = (4 * taps).next_power_of_two();
        let mut p = RealFftPlanner::<f64>::new();
        let (fwd, inv) = (p.plan_fft_forward(size), p.plan_fft_inverse(size));
        let spectra = |h: Vec<f64>| {
            if h.iter().all(|v| *v == 0.0) {
                return None;
            }
            let mut t: Vec<f64> = h.iter().map(|v| v / size as f64).collect();
            t.resize(size, 0.0);
            let mut f = fwd.make_output_vec();
            fwd.process(&mut t, &mut f).expect("sizes from the plan");
            Some(f)
        };
        Run {
            taps: if idle { vec![None; self.mics] } else { all.into_iter().map(spectra).collect() },
            idle,
            held: vec![vec![0.0; size]; self.mics],
            fresh: taps,
            kept: taps,
            centre: self.centre(),
            drop: self.centre(),
            taken: 0,
            given: 0,
            fwd,
            inv,
        }
    }

    /// A whole take through it: as long as it was, from the anchor's first sample.
    pub fn clean<X: AsRef<[f64]>>(&self, x: &[X]) -> Vec<f64> {
        let mut out = vec![];
        let mut run = self.run();
        run.push(x, &mut out);
        run.finish(&mut out);
        out
    }
}

/// A take on its way through a [`Filter`]. Pieces of any size give the same bits.
pub struct Run {
    /// As spectra, by mic: None for one that adds nothing.
    taps: Vec<Option<Vec<Complex<f64>>>>,
    /// Nothing's added at all.
    idle: bool,
    /// By mic: the last `kept` samples of what's been worked through, then what's come since, to
    /// `fresh`.
    held: Vec<Vec<f64>>,
    fresh: usize,
    kept: usize,
    centre: usize,
    /// What's still to be dropped, from before the take began.
    drop: usize,
    taken: usize,
    given: usize,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
}

impl Run {
    /// More of every mic, all as long. What's ready goes on the end of `out`.
    pub fn push<X: AsRef<[f64]>>(&mut self, x: &[X], out: &mut Vec<f64>) {
        assert_eq!(x.len(), self.held.len(), "as many sounds as mics");
        let n = x.first().map_or(0, |x| x.as_ref().len());
        assert!(x.iter().all(|x| x.as_ref().len() == n), "every mic as long as the first");
        self.taken += n;
        let mut from = 0;
        while from < n {
            let size = self.held[0].len();
            let now = (size - self.fresh).min(n - from);
            for (held, x) in self.held.iter_mut().zip(x) {
                held[self.fresh..self.fresh + now].copy_from_slice(&x.as_ref()[from..from + now]);
            }
            (self.fresh, from) = (self.fresh + now, from + now);
            if self.fresh == size {
                self.block(out);
            }
        }
    }

    /// The end of the take: the rest goes on the end of `out`, which is then as long as it was.
    pub fn finish(mut self, out: &mut Vec<f64>) {
        while self.given < self.taken {
            self.held.iter_mut().for_each(|h| h[self.fresh..].fill(0.0));
            self.block(out);
        }
    }

    fn block(&mut self, out: &mut Vec<f64>) {
        let size = self.held[0].len();
        // The anchor as it was, half a frame back so that the filter's middle is on it.
        let anchor = self.kept - self.centre..size - self.centre;
        let mut y = self.held[0][anchor].to_vec();
        if !self.idle {
            let mut all = self.fwd.make_output_vec();
            let (mut t, mut f) = (vec![0.0; size], self.fwd.make_output_vec());
            for (held, h) in self.held.iter().zip(&self.taps) {
                let Some(h) = h else { continue };
                t.copy_from_slice(held);
                self.fwd.process(&mut t, &mut f).expect("sizes from the plan");
                all.iter_mut().zip(&f).zip(h).for_each(|((a, x), h)| *a += x * h);
            }
            // Nothing but rounding, and the inverse wants nothing there.
            all[0].im = 0.0;
            all[size / 2].im = 0.0;
            self.inv.process(&mut all, &mut t).expect("sizes from the plan");
            y.iter_mut().zip(&t[self.kept..]).for_each(|(y, t)| *y += t);
        }
        let skip = self.drop.min(y.len());
        self.drop -= skip;
        let most = (y.len() - skip).min(self.taken - self.given);
        out.extend_from_slice(&y[skip..skip + most]);
        self.given += most;
        self.held.iter_mut().for_each(|h| h.copy_within(size - self.kept.., 0));
        self.fresh = self.kept;
    }
}
