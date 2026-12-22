//! What the process is, found before anything is read off it.

use analyze_bench::response::sweep_of;
use analyze_testkit::measure::{latency, null, peak};
use analyze_testkit::rigs::{self, Unit, same};
use analyze_testkit::signal::noise;
use core_units::{db_to_gain as level, gain_to_db_floored as db};

/// The loudest the process is tried for being linear, dBFS, or the plan's ceiling if that's lower;
/// and what an impulse is played at.
pub(crate) const LINEAR_DB: f64 = -6.0;
/// How far under its output what's left must be, for a process to count as linear or steady, dB.
const WITHIN_DB: f64 = -100.0;
/// How far under, for a sweep to be read: 1%, the 0.1 dB a sweep is good for.
const MILD_DB: f64 = -40.0;
/// How late the late one is, samples: a prime, so not a whole number of any block.
const LATE: usize = 331;
/// How long an impulse is listened to, seconds: past the ring of any EQ's band.
const RING_SECS: usize = 2;

/// One thing found: whether it's so, and in words.
#[derive(Clone, Debug, PartialEq)]
pub struct Gate {
    pub ok: bool,
    pub said: String,
}

/// What the process is.
#[derive(Clone, Debug, PartialEq)]
pub struct Gates {
    /// Every sample out a number, on the trials ([`rigs::trials`]) and on every probe played.
    pub finite: Gate,
    /// As late 34 dB quieter, and as late later.
    pub latency: Gate,
    /// How late, in samples, if that held.
    pub samples: Option<f64>,
    pub linear: Gate,
    pub time_invariant: Gate,
    pub deterministic: Gate,
    /// No probe but the trials went over the plan's ceiling.
    pub probe_under_ceiling: Gate,
    /// Linear enough for a sweep.
    pub(crate) mild: bool,
    /// What an impulse gave back, for one of 1.0.
    pub(crate) impulse: Vec<f64>,
}

/// `x` through `u`, 1,024 samples at a time.
pub(crate) fn through<U: Unit>(u: &mut U, x: &[f64]) -> Vec<f64> {
    let mut y = x.to_vec();
    y.chunks_mut(1024).for_each(|b| u.process(b));
    y
}

/// How far `got` is from `want`, dB under `want`'s own peak.
fn off(got: &[f64], want: &[f64]) -> f64 {
    let left = null(got, want);
    if left == 0.0 { -300.0 } else { db(left / peak(want).max(1e-300)) }
}

/// `x`, its peak 1.0.
fn to_one(x: Vec<f64>) -> Vec<f64> {
    let top = peak(&x);
    x.into_iter().map(|v| v / top).collect()
}

impl Gates {
    pub(crate) fn find<U: Unit>(make: &impl Fn() -> U, rate: u32, ceiling_db: f64) -> Gates {
        let run = |x: &[f64]| through(&mut make(), x);
        let finite = match rigs::try_finite(make, rate) {
            Ok(()) => Gate { ok: true, said: "on every trial".into() },
            Err(name) => Gate { ok: false, said: format!("a sample that's not a number on {name}") },
        };

        let top_db = LINEAR_DB.min(ceiling_db);
        let n = rate as usize / 4;
        let (a, b) = (noise(n, 1.0, 21), noise(n, 1.0, 22));
        let at = |x: &[f64], g: f64| x.iter().map(|v| v * g).collect::<Vec<f64>>();
        let top = level(top_db);
        let loud = run(&at(&a, top));

        // Not equal to the bit isn't unequal for a NaN: `off` would lose one, so it's never linear.
        let whole = loud.iter().all(|v| v.is_finite());
        let mut worst = -300.0f64;
        for d in [top_db - 34.0, top_db - 14.0] {
            worst = worst.max(off(&run(&at(&a, level(d))), &at(&loud, level(d) / top)));
        }
        // Two sounds together, and not only two alike: a de-esser moves by its band's share of a sound
        // and not by its level, so white noise never moves it, however loud (found on `deess` as this
        // was written). A tone swept through every band does.
        let sweep = to_one(sweep_of(1.0, rate).samples(rate));
        let under = noise(sweep.len(), 1.0, 23);
        for (x, y) in [(&a, &b), (&under, &sweep)] {
            let (x, y) = (at(x, 0.5 * top), at(y, 0.5 * top));
            let both: Vec<f64> = x.iter().zip(&y).map(|(x, y)| x + y).collect();
            let apart: Vec<f64> = run(&x).iter().zip(&run(&y)).map(|(x, y)| x + y).collect();
            worst = worst.max(off(&run(&both), &apart));
        }
        let linear = Gate {
            ok: whole && worst <= WITHIN_DB,
            said: format!("within {worst:.1} dB, up to {top_db} dBFS"),
        };

        let mut late = vec![0.0; LATE];
        late.extend(at(&a, top));
        let moved = off(&run(&late)[LATE..], &loud);
        let time_invariant = Gate {
            ok: whole && moved <= WITHIN_DB,
            said: format!("within {moved:.1} dB, {LATE} samples later"),
        };

        let two = || {
            let (mut u, mut l, mut r) = (make(), at(&a, top), at(&b, top));
            l.chunks_mut(1024).zip(r.chunks_mut(1024)).for_each(|(l, r)| u.process2(l, r));
            (l, r)
        };
        let (p, q) = (two(), two());
        let again = same(&loud, &run(&at(&a, top))) && same(&p.0, &q.0) && same(&p.1, &q.1);
        let deterministic = Gate {
            ok: again,
            said: if again { "the same twice, to the bit" } else { "two fresh units differ" }.into(),
        };

        // The impulse, quiet and loud, and later.
        let ring = |d: f64, at: usize| -> Vec<f64> {
            let mut x = vec![0.0; at + RING_SECS * rate as usize];
            x[at] = level(d);
            run(&x)[at..].iter().map(|v| v / level(d)).collect()
        };
        let impulse = ring(top_db, 0);
        let first = latency(&impulse, rate);
        let whole_samples = |l: Option<f64>| l.map(f64::round);
        let steady = [(top_db - 34.0, 0), (top_db, 1000)]
            .map(|(d, at)| whole_samples(latency(&ring(d, at), rate)) == whole_samples(first));
        let (gate, samples) = match first {
            None => (Gate { ok: false, said: "nothing came back of an impulse".into() }, None),
            Some(l) if !l.is_finite() => {
                (Gate { ok: false, said: "an impulse came back as no number".into() }, None)
            }
            Some(l) if steady != [true, true] => {
                let when = if steady[0] { "later" } else { "quieter" };
                (Gate { ok: false, said: format!("{l} samples late, and otherwise {when}") }, None)
            }
            Some(l) => (Gate { ok: true, said: format!("{l} samples, at every try") }, Some(l)),
        };
        Gates {
            finite,
            latency: gate,
            samples,
            linear,
            time_invariant,
            deterministic,
            probe_under_ceiling: Gate { ok: true, said: "every probe".into() },
            mild: whole && worst <= MILD_DB,
            impulse,
        }
    }

    /// Each, by its name in the report.
    pub fn list(&self) -> [(&'static str, &Gate); 6] {
        [
            ("finite", &self.finite),
            ("latency", &self.latency),
            ("linear", &self.linear),
            ("time_invariant", &self.time_invariant),
            ("deterministic", &self.deterministic),
            ("probe_under_ceiling", &self.probe_under_ceiling),
        ]
    }
}
