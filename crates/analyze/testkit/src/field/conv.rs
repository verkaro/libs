//! Many sounds into many mics: partitioned convolution a block at a time, each sound's spectrum
//! worked out once however many mics hear it, and a mic's responses changed as it runs.
//!
//! Not `dsp-conv`, which is for JACK's thread: one channel in and one out, in `f32`. A room here
//! is forty to three hundred sounds at eight mics, in `f64`, and runs on no such thread.

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// A response in partitions, as spectra.
#[derive(Clone)]
pub struct Parts(Vec<Vec<Complex<f64>>>);

/// The transforms for one size of block.
#[derive(Clone)]
pub struct Plan {
    b: usize,
    fwd: Arc<dyn RealToComplex<f64>>,
    inv: Arc<dyn ComplexToReal<f64>>,
}

impl Plan {
    pub fn new(b: usize) -> Plan {
        let mut p = RealFftPlanner::<f64>::new();
        Plan { b, fwd: p.plan_fft_forward(2 * b), inv: p.plan_fft_inverse(2 * b) }
    }

    /// The block, in frames.
    pub fn block(&self) -> usize {
        self.b
    }

    /// `ir` in partitions, as far as there's anything in it.
    pub fn parts(&self, ir: &[f64]) -> Parts {
        let ir = &ir[..ir.iter().rposition(|v| *v != 0.0).map_or(0, |k| k + 1)];
        let scale = 1.0 / (2 * self.b) as f64;
        Parts(
            ir.chunks(self.b)
                .map(|c| {
                    let mut t = vec![0.0; 2 * self.b];
                    t.iter_mut().zip(c).for_each(|(t, v)| *t = v * scale);
                    let mut f = self.fwd.make_output_vec();
                    self.fwd.process(&mut t, &mut f).expect("sizes from the plan");
                    f
                })
                .collect(),
        )
    }
}

/// One sound on its way to one output, and the way it went before, while that fades.
struct Route {
    from: usize,
    parts: Parts,
    was: Option<Parts>,
}

/// One sound: the block before and this one, and its spectra, newest at `newest`.
struct Source {
    lin: Vec<f64>,
    fdl: Vec<Vec<Complex<f64>>>,
    newest: usize,
}

pub struct Conv {
    plan: Plan,
    sources: Vec<Source>,
    /// By output.
    routes: Vec<Vec<Route>>,
}

impl Conv {
    /// `sources` sounds into `outs` outputs, no response longer than `longest` frames.
    pub fn new(plan: &Plan, sources: usize, outs: usize, longest: usize) -> Conv {
        let zero = vec![Complex::new(0.0, 0.0); plan.b + 1];
        let n = longest.div_ceil(plan.b).max(1);
        Conv {
            plan: plan.clone(),
            sources: (0..sources)
                .map(|_| Source { lin: vec![0.0; 2 * plan.b], fdl: vec![zero.clone(); n], newest: 0 })
                .collect(),
            routes: (0..outs).map(|_| vec![]).collect(),
        }
    }

    /// Source `from` reaches output `to` by `parts`. If it did already, it fades to this way over
    /// the next block.
    pub fn route(&mut self, from: usize, to: usize, parts: Parts) {
        assert!(parts.0.len() <= self.sources[from].fdl.len(), "a longer response than was said");
        match self.routes[to].iter_mut().find(|r| r.from == from) {
            Some(r) => {
                let old = std::mem::replace(&mut r.parts, parts);
                r.was.get_or_insert(old);
            }
            None => self.routes[to].push(Route { from, parts, was: None }),
        }
    }

    /// A block of every source in, a block of every output out (written over).
    pub fn run(&mut self, x: &[Vec<f64>], y: &mut [Vec<f64>]) {
        let b = self.plan.b;
        let mut time = vec![0.0; 2 * b];
        for (s, x) in self.sources.iter_mut().zip(x) {
            s.lin.copy_within(b.., 0);
            s.lin[b..].copy_from_slice(x);
            time.copy_from_slice(&s.lin);
            s.newest = (s.newest + 1) % s.fdl.len();
            self.plan.fwd.process(&mut time, &mut s.fdl[s.newest]).expect("sizes from the plan");
        }
        // The outputs shared among the machine's threads, when there's enough to do: each is worked out
        // the same way whoever does it.
        let work: usize = self.routes.iter().flatten().map(|r| r.parts.0.len() * b).sum();
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        let threads = threads.min(1 + work / 200_000);
        let (plan, sources) = (&self.plan, &self.sources[..]);
        let mut shares: Vec<Vec<(&mut Vec<Route>, &mut Vec<f64>)>> = (0..threads).map(|_| vec![]).collect();
        // Every output of one group is as much work as another, so dealt out in turn.
        for (k, out) in self.routes.iter_mut().zip(y).enumerate() {
            shares[k % threads].push(out);
        }
        std::thread::scope(|s| {
            let mine = shares.pop();
            for share in shares {
                s.spawn(move || share.into_iter().for_each(|(routes, y)| plan.output(sources, routes, y)));
            }
            mine.into_iter().flatten().for_each(|(routes, y)| plan.output(sources, routes, y));
        });
    }
}

impl Plan {
    /// One output's block, fading from the old way to the new if any of its routes has one.
    fn output(&self, sources: &[Source], routes: &mut [Route], y: &mut [f64]) {
        let b = self.b;
        let mut time = vec![0.0; 2 * b];
        self.sum(sources, routes, false, &mut time);
        y.copy_from_slice(&time[b..]);
        if routes.iter().any(|r| r.was.is_some()) {
            self.sum(sources, routes, true, &mut time);
            for (k, (y, old)) in y.iter_mut().zip(&time[b..]).enumerate() {
                let t = (k + 1) as f64 / b as f64;
                *y = t * *y + (1.0 - t) * old;
            }
            routes.iter_mut().for_each(|r| r.was = None);
        }
    }

    /// Every route added up, by its old way if it has one and `old` is asked for, back in time.
    fn sum(&self, sources: &[Source], routes: &[Route], old: bool, time: &mut [f64]) {
        let mut acc = vec![Complex::new(0.0, 0.0); self.b + 1];
        for r in routes {
            let s = &sources[r.from];
            let n = s.fdl.len();
            let parts = if old { r.was.as_ref().unwrap_or(&r.parts) } else { &r.parts };
            for (k, h) in parts.0.iter().enumerate() {
                for ((a, x), h) in acc.iter_mut().zip(&s.fdl[(s.newest + n - k) % n]).zip(h) {
                    *a += x * h;
                }
            }
        }
        // Nothing but rounding, and the inverse wants nothing there.
        acc[0].im = 0.0;
        acc[self.b].im = 0.0;
        self.inv.process(&mut acc, time).expect("sizes from the plan");
    }
}
