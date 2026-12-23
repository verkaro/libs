//! What the process is, found before anything is read off it.

use analyze_bench::response::sweep_of;
use analyze_testkit::measure::{latency, null, peak};
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::noise;
use core_units::{db_to_gain as level, gain_to_db_floored as db};

use crate::way::Way;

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
    /// How late, in samples, if that held; or what the spec says, if it does.
    pub samples: Option<f64>,
    /// How late an impulse came back, whatever the spec says.
    pub(crate) heard: Result<f64, String>,
    pub linear: Gate,
    pub time_invariant: Gate,
    pub deterministic: Gate,
    /// No probe but the trials went over the plan's ceiling.
    pub probe_under_ceiling: Gate,
    /// By files: the sync mark found on every probe, as late each time. `None` in-process, or if it's off.
    pub mark: Option<Gate>,
    /// By files: as much came back as was played.
    pub length: Option<Gate>,
    /// The mark was still sounding when the probes began: nothing read is the probe's alone.
    pub(crate) ringing: Option<String>,
    /// Linear enough for a sweep.
    pub(crate) mild: bool,
    /// What an impulse gave back, for one of 1.0, and the least it can be told by, dB.
    pub(crate) impulse: Vec<f64>,
    pub(crate) impulse_rel: f64,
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

/// Every trial, one channel and two, for a sample that isn't a number.
fn finite(way: &mut dyn Way, rate: u32) -> Result<Gate, String> {
    let whole = |y: &[Vec<f64>]| y.iter().flatten().all(|v| v.is_finite());
    for (name, x) in rigs::trials(rate) {
        let mut bad = (!whole(&way.play(&format!("trial: {name}"), &[&x])?.y)).then(|| name.to_string());
        if way.two() {
            let (name, r) = (format!("{name}, two channels"), x.iter().map(|v| -0.5 * v).collect::<Vec<_>>());
            if !whole(&way.play(&format!("trial: {name}"), &[&x, &r])?.y) {
                bad.get_or_insert(name);
            }
        }
        if let Some(name) = bad {
            return Ok(Gate { ok: false, said: format!("a sample that's not a number on {name}") });
        }
    }
    Ok(Gate { ok: true, said: "on every trial".into() })
}

impl Gates {
    /// `declared` is how late the spec says it is. An error is what stopped the way in, not a finding.
    pub(crate) fn find(
        way: &mut dyn Way,
        rate: u32,
        ceiling_db: f64,
        declared: Option<u32>,
    ) -> Result<Gates, String> {
        let finite = finite(way, rate)?;
        let mut run = |name: &str, x: &[f64]| way.play(name, &[x]).map(|mut b| b.y.remove(0));

        let top_db = LINEAR_DB.min(ceiling_db);
        let n = rate as usize / 4;
        let (a, b) = (noise(n, 1.0, 21), noise(n, 1.0, 22));
        let at = |x: &[f64], g: f64| x.iter().map(|v| v * g).collect::<Vec<f64>>();
        let top = level(top_db);
        let loud = run("noise", &at(&a, top))?;

        // Not equal to the bit isn't unequal for a NaN: `off` would lose one, so it's never linear.
        let whole = loud.iter().all(|v| v.is_finite());
        let mut worst = -300.0f64;
        for d in [top_db - 34.0, top_db - 14.0] {
            let quieter = run(&format!("noise, at {d} dBFS"), &at(&a, level(d)))?;
            worst = worst.max(off(&quieter, &at(&loud, level(d) / top)));
        }
        // Two sounds together, and not only two alike: a de-esser moves by its band's share of a sound
        // and not by its level, so white noise never moves it, however loud (found on `deess` as this
        // was written). A tone swept through every band does.
        let sweep = to_one(sweep_of(1.0, rate).samples(rate));
        let under = noise(sweep.len(), 1.0, 23);
        for (what, x, y) in [("two noises", &a, &b), ("noise and a sweep", &under, &sweep)] {
            let (x, y) = (at(x, 0.5 * top), at(y, 0.5 * top));
            let both: Vec<f64> = x.iter().zip(&y).map(|(x, y)| x + y).collect();
            let first = run(&format!("{what}: the first"), &x)?;
            let second = run(&format!("{what}: the second"), &y)?;
            let apart: Vec<f64> = first.iter().zip(&second).map(|(x, y)| x + y).collect();
            worst = worst.max(off(&run(&format!("{what}: both"), &both)?, &apart));
        }
        let linear = Gate {
            ok: whole && worst <= WITHIN_DB,
            said: format!("within {worst:.1} dB, up to {top_db} dBFS"),
        };

        let mut late = vec![0.0; LATE];
        late.extend(at(&a, top));
        let moved = off(&run(&format!("noise, {LATE} samples later"), &late)?[LATE..], &loud);
        let time_invariant = Gate {
            ok: whole && moved <= WITHIN_DB,
            said: format!("within {moved:.1} dB, {LATE} samples later"),
        };

        let again = run("noise, a second time", &at(&a, top))?;

        // The impulse, quiet and loud, and later.
        let mut ring = |d: f64, at: usize| -> Result<(Vec<f64>, f64), String> {
            let mut x = vec![0.0; at + RING_SECS * rate as usize];
            x[at] = level(d);
            let back = way.play(&format!("an impulse at {d} dBFS after {at}"), &[&x])?;
            Ok((back.y[0][at..].iter().map(|v| v / level(d)).collect(), back.rel))
        };
        let (impulse, impulse_rel) = ring(top_db, 0)?;
        let first = latency(&impulse, rate);
        let whole_samples = |l: Option<f64>| l.map(f64::round);
        let mut steady = [true; 2];
        for (ok, (d, at)) in steady.iter_mut().zip([(top_db - 34.0, 0), (top_db, 1000)]) {
            *ok = whole_samples(latency(&ring(d, at)?.0, rate)) == whole_samples(first);
        }
        let heard = match first {
            None => Err("nothing came back of an impulse".into()),
            Some(l) if !l.is_finite() => Err("an impulse came back as no number".into()),
            Some(l) if steady != [true, true] => {
                let when = if steady[0] { "later" } else { "quieter" };
                Err(format!("{l} samples late, and otherwise {when}"))
            }
            Some(l) => Ok(l),
        };
        let latency = match (declared, &heard) {
            (Some(l), _) => Gate { ok: true, said: format!("{l} samples, by the spec") },
            (_, Ok(l)) => Gate { ok: true, said: format!("{l} samples, at every try") },
            (_, Err(said)) => Gate { ok: false, said: said.clone() },
        };

        // The same twice, in one channel and two.
        let mut twice = vec![(loud, again)];
        if way.two() {
            let (l, r) = (at(&a, top), at(&b, top));
            let first = way.play("noise in both channels", &[&l, &r])?.y;
            let second = way.play("noise in both channels, a second time", &[&l, &r])?.y;
            twice.extend(first.into_iter().zip(second));
        }
        let deterministic = match way.same_within() {
            None => {
                let ok = twice.iter().all(|(a, b)| same(a, b));
                Gate {
                    ok,
                    said: if ok { "the same twice, to the bit" } else { "two fresh units differ" }.into(),
                }
            }
            Some(db) => {
                let worst = twice.iter().map(|(a, b)| off(a, b)).fold(-300.0, f64::max);
                let whole = twice.iter().all(|(a, b)| a.iter().chain(b).all(|v| v.is_finite()));
                Gate { ok: whole && worst <= db, said: format!("within {worst:.1} dB, twice") }
            }
        };

        let mut gates = Gates {
            finite,
            latency,
            samples: declared.map(f64::from).or(heard.as_ref().ok().copied()),
            heard,
            linear,
            time_invariant,
            deterministic,
            probe_under_ceiling: Gate { ok: true, said: "every probe".into() },
            mark: None,
            length: None,
            ringing: None,
            mild: whole && worst <= MILD_DB,
            impulse,
            impulse_rel,
        };
        gates.look_between(way)?;
        Ok(gates)
    }

    /// What the files between have shown so far.
    pub(crate) fn look_between(&mut self, way: &mut dyn Way) -> Result<(), String> {
        let found = way.between()?;
        (self.mark, self.length, self.ringing) = (found.mark, found.length, found.ringing);
        Ok(())
    }

    /// Each, by its name in the report.
    pub fn list(&self) -> Vec<(&'static str, &Gate)> {
        let mut all = vec![
            ("finite", &self.finite),
            ("latency", &self.latency),
            ("linear", &self.linear),
            ("time_invariant", &self.time_invariant),
            ("deterministic", &self.deterministic),
            ("probe_under_ceiling", &self.probe_under_ceiling),
        ];
        all.extend(self.mark.as_ref().map(|g| ("mark", g)));
        all.extend(self.length.as_ref().map(|g| ("length", g)));
        all
    }
}
