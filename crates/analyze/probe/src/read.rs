//! Playing each check's probe and reading its measure.

use std::collections::BTreeMap;
use std::rc::Rc;

use analyze_bench::levels;
use analyze_bench::response::{deconvolve, thirds};
use analyze_bench::signal::{Maker, Part, Signal, What};
use analyze_testkit::measure::{self, Fit, beside, fit_knee, harmonics, products, tone};
use analyze_testkit::rigs::{self, Unit};
use analyze_testkit::signal::{self, sine, telling, whole_cycles};
use core_units::{db_to_gain as level, gain_to_db_floored as db};

use crate::gates::{Gates, LINEAR_DB};
use crate::report::{Asked, Got, Judged, Outcome, Ran, Reading, Report};
use crate::spec::{Axis, Check, Measure, Method, Plan, Probe, Weighting};
use crate::way::{Units, Way};

mod kinds;
mod moved;

/// How long a tone runs before it's read, unless a check says.
const SETTLE_SECS: f64 = 0.5;
/// The level of a probe where a check needn't say: a response's tones, and what moves.
const QUIET_DB: f64 = -20.0;
/// The gain a phase or a delay isn't read under, dB.
const NO_PHASE_DB: f64 = -60.0;
/// The least area a loop is trusted at, full scale squared.
const LOOP_FLOOR: f64 = 1e-9;
/// The quietest click counted, dBFS.
const CLICK_DB: f64 = -100.0;
/// How far a fitted curve may lie from what was read, dB.
const FIT_WITHIN_DB: f64 = 0.5;
const SWEEP_SECS: f64 = 2.0;
/// The latest a process can be and still be lined up, seconds: the most the sync mark is looked for.
const ROOM_SECS: f64 = analyze_bench::signal::MARK_GAP_SECS;

/// What a process was played, and what it gave back.
struct Played {
    x: Vec<f64>,
    y: Vec<f64>,
    /// How many samples came back.
    got: usize,
    /// The least that can be told in it, dBFS, and beside the loudest thing in it, dB: `way::Back`'s.
    abs: f64,
    rel: f64,
}

/// A stretch of a steady tone, to read: the tone, and where.
struct Place {
    on: Rc<Played>,
    hz: f64,
    from: usize,
    len: usize,
}

/// Bursts played: where each level lies, as the bench has it, and the gain through them over time,
/// `(seconds, dB)`.
struct Burst {
    signal: Signal,
    gain: Vec<(f64, f64)>,
    hz: f64,
}

/// A loop: the input, the output lined up with it, how many cycles, and the least that can be told, dB.
struct Drawn {
    x: Vec<f64>,
    y: Vec<f64>,
    cycles: f64,
    rel: f64,
}

struct Run<'a> {
    way: &'a mut dyn Way,
    plan: &'a Plan,
    rate: u32,
    gates: Gates,
    /// Each probe is played once, however many checks read it.
    played: BTreeMap<String, Rc<Played>>,
    /// The sweep's third-octave centres, Hz and dB, once it's been played.
    swept: Option<(Vec<(f64, f64)>, f64)>,
}

/// Every check of the plan, each probe through a fresh unit from `make`: a report.
pub fn run<U: Unit>(plan: &Plan, make: impl Fn() -> U) -> Report {
    run_way(plan, &mut Units(make)).expect("nothing in-process stops it")
}

/// [`run`], whatever the probes go through. An error is what stopped it from being played at all.
pub(crate) fn run_way(plan: &Plan, way: &mut dyn Way) -> Result<Report, String> {
    let gates = Gates::find(way, plan.rate, plan.ceiling_dbfs, plan.process.latency_samples)?;
    let mut run = Run { way, plan, rate: plan.rate, gates, played: BTreeMap::new(), swept: None };
    let mut outcomes = vec![];
    for c in &plan.checks {
        outcomes.push(run.check(c));
    }
    run.gates.look_between(run.way)?;
    Ok(Report {
        name: plan.name.clone(),
        rate: plan.rate,
        of: Judged::Process(Box::new(Ran {
            way: "in-process",
            process: plan.process.clone(),
            gates: run.gates,
        })),
        pack: plan.pack.clone(),
        outcomes,
        also: Default::default(),
    })
}

fn number(value: f64, floor: impl Into<Option<f64>>, method: &'static str) -> Result<Reading, String> {
    Ok(Reading::new(Got::Number(value, floor.into()), method))
}

fn flag(is: bool, method: &'static str) -> Result<Reading, String> {
    Ok(Reading::new(Got::Flag(is), method))
}

const DFT: &str = "dft-whole-cycles";

/// The least level a click could have and be sure to be found anywhere in `y`, by one finder or the other:
/// `analyze-defects` wants it so far over the 10 ms round it, and `ticks` says for itself.
fn sure_to(y: &[f64], rate: u32, ticks: Option<&measure::Ticks>) -> f64 {
    let (ms, half) = (rate as usize / 1000, (0.5 * analyze_defects::AROUND * rate as f64) as usize);
    (0..y.len() / ms).fold(0.0f64, |most, k| {
        let mid = k * ms + ms / 2;
        let round = &y[mid.saturating_sub(half)..(mid + half).min(y.len())];
        let by_defects = level(analyze_defects::ABOVE_DB) * measure::rms(round);
        let by_ticks = ticks.and_then(|t| t.hidden.get(mid * 1000 / rate as usize)).copied();
        most.max(by_ticks.unwrap_or(f64::INFINITY).min(by_defects))
    })
}

impl Run<'_> {
    fn n(&self, secs: f64) -> usize {
        (secs * self.rate as f64).round() as usize
    }

    fn check(&mut self, c: &Check) -> Outcome {
        let mut places: Vec<_> = c.expect.points().into_iter().map(Some).collect();
        if places.is_empty() {
            places.push(None);
        }
        let mut readings = vec![];
        for point in places {
            // The check as it is at this point.
            let mut here = c.clone();
            let mut at = 0.0;
            if let Some(p) = point {
                match c.measure.info().axis {
                    Some(Axis::Hz) => here.at_hz = Some(p.at),
                    Some(Axis::Dbfs) => here.at_dbfs = Some(p.at),
                    _ => at = p.at,
                }
            }
            let read = self.read(&here, at);
            // What the files showed, this one's probe among them, comes before what was read.
            let read = self.gates.look_between(self.way).and_then(|()| self.sound(c.measure)).and(read);
            readings.push((point, read));
        }
        Outcome::of(Asked::Process(c.clone()), readings)
    }

    /// Whether anything of `m` can be believed, by files: `Err` is why not.
    fn sound(&self, m: Measure) -> Result<(), String> {
        let Gates { mark, length, ringing, .. } = &self.gates;
        // How long it is is what `length` says, cut short or not.
        if matches!(m, Measure::Finite | Measure::Length) {
            return Ok(());
        }
        if let Some(g) = length.as_ref().filter(|g| !g.ok) {
            return Err(format!("what came back was cut short: {}", g.said));
        }
        if let Some(said) = ringing {
            return Err(said.clone());
        }
        use Measure::*;
        let timed = matches!(
            m,
            Phase
                | GroupDelay
                | Latency
                | Transfer
                | Hysteresis
                | Attack
                | Release
                | Overshoot
                | Null
                | RepeatTime
                | Tail
        );
        match mark.as_ref().filter(|g| timed && !g.ok) {
            Some(g) => Err(format!("it can't be timed, the sync mark was {}", g.said)),
            None => Ok(()),
        }
    }

    /// `x` through a fresh process, and what followed: `key` names it, so it's played once.
    fn play(&mut self, key: String, x: impl FnOnce() -> Vec<f64>) -> Result<Rc<Played>, String> {
        let on = match self.played.get(&key) {
            Some(p) => p.clone(),
            None => {
                let x = x();
                if measure::peak(&x) > level(self.plan.ceiling_dbfs) * (1.0 + 1e-9) {
                    self.gates.probe_under_ceiling.ok = false;
                    self.gates.probe_under_ceiling.said = format!("{key} goes over it");
                }
                let mut back = self.way.play(&key, &[&x])?;
                let y = back.y.remove(0);
                if !y.iter().all(|v| v.is_finite()) && self.gates.finite.ok {
                    self.gates.finite.ok = false;
                    self.gates.finite.said = format!("a sample that's not a number on {key}");
                }
                let p = Rc::new(Played { x, y, got: back.got, abs: back.abs, rel: back.rel });
                self.played.insert(key.clone(), p.clone());
                p
            }
        };
        if on.y.iter().all(|v| v.is_finite()) { Ok(on) } else { Err(format!("not a number on {key}")) }
    }

    /// How late, in whole samples: what's timed, or drawn against the input, is lined up by it.
    fn late(&self, for_what: &str) -> Result<usize, String> {
        let l = self.gates.samples.ok_or(format!("its latency isn't steady: {}", self.gates.latency.said))?;
        if l > self.room() as f64 {
            Err(format!("it's {l} samples late, and past {ROOM_SECS} s {for_what} can't be lined up"))
        } else if l.fract() == 0.0 {
            Ok(l as usize)
        } else {
            Err(format!("it's {l:.3} samples late, not a whole number, so {for_what} can't be lined up"))
        }
    }

    /// How much longer than it's read a probe is that has to be lined up: the same for any process, so a
    /// probe can be made before the process has been heard.
    fn room(&self) -> usize {
        self.n(ROOM_SECS)
    }

    fn needs_impulse(&self) -> Result<(), String> {
        for (name, g) in [("linear", &self.gates.linear), ("time-invariant", &self.gates.time_invariant)] {
            if !g.ok {
                return Err(format!("an impulse is for a process that's {name}, and this is {}", g.said));
            }
        }
        Ok(())
    }

    /// One tone at one level, settled, and where to read it.
    fn tone_at(&mut self, hz: f64, dbfs: f64, c: &Check) -> Result<Place, String> {
        let rate = self.rate;
        let len = whole_cycles(hz, rate, self.n(0.2))
            .ok_or(format!("{hz} Hz has no whole number of cycles within 1.2 s: choose another"))?;
        let from = self.n(c.settle_secs.unwrap_or(SETTLE_SECS));
        let on = self.play(format!("a tone of {hz} Hz at {dbfs} dBFS over {from} and {len}"), || {
            sine(hz, level(dbfs), from + len, rate)
        })?;
        Ok(Place { on, hz, from, len })
    }

    /// The level steps up to the ceiling, and where to read the one at `dbfs`.
    fn step_at(&mut self, dbfs: f64, c: &Check) -> Result<Place, String> {
        let (rate, top) = (self.rate, self.plan.ceiling_dbfs);
        let len = self.n(0.1);
        let each = self.n(c.settle_secs.unwrap_or(0.1)) + len;
        let on = self.play(format!("the level steps, each over {each}"), || {
            let steps: Vec<f64> = (-80..=0).map(f64::from).filter(|d| *d <= top).collect();
            signal::levels(1000.0, &steps, each as f64 / rate as f64, rate).0
        })?;
        Ok(Place { on, hz: 1000.0, from: (dbfs + 80.0) as usize * each + each - len, len })
    }

    fn place(&mut self, c: &Check) -> Result<Place, String> {
        let dbfs = c.at_dbfs.unwrap_or(QUIET_DB);
        match c.on() {
            Probe::LevelSteps => self.step_at(dbfs, c),
            _ => self.tone_at(c.at_hz.unwrap_or(1000.0), dbfs, c),
        }
    }

    /// What's read off one steady tone.
    fn steady(&mut self, c: &Check) -> Result<Reading, String> {
        let (p, rate) = (self.place(c)?, self.rate);
        if self.way.only_making() {
            return Err("only made".into());
        }
        let y = &p.on.y;
        let (a, _) = tone(y, p.hz, rate, p.from, p.len);
        let played = tone(&p.on.x, p.hz, rate, p.from, p.len).0;
        // What a reading at `hz` stands on, as a level.
        let under = |hz: f64| db(beside(y, hz, p.hz, rate, p.from, p.len)).max(p.on.abs);
        if c.measure == Measure::Dc {
            return number(measure::dc(&y[p.from..p.from + p.len]), None, "mean");
        }
        if db(a) <= under(p.hz) {
            return Err(format!("nothing of the tone came back over {:.1} dBFS", under(p.hz)));
        }
        match c.measure {
            Measure::Gain | Measure::Response => {
                return number(db(a / played), under(p.hz) - db(played), DFT);
            }
            Measure::StaticCurve => return number(db(a), under(p.hz), DFT),
            Measure::ThdN => {
                let r = measure::thd_n(y, p.hz, rate, p.from, p.len);
                return number(db(r), p.on.rel, "all-but-the-fundamental");
            }
            _ => {}
        }
        // The harmonics, and what each stands on; and for however many together, no less than the
        // arithmetic leaves of the fundamental.
        let most = if c.measure == Measure::Harmonic { c.harmonic.unwrap_or(2) } else { usize::MAX };
        let list = harmonics(y, p.hz, rate, p.from, p.len, most);
        let floors: Vec<f64> =
            (1..=list.len()).map(|n| beside(y, n as f64 * p.hz, p.hz, rate, p.from, p.len)).collect();
        let least = a * level(p.on.rel);
        let over = |v: f64| db(v / a);
        let together = |f: &[f64]| f.iter().map(|v| v * v).sum::<f64>().sqrt();
        match c.measure {
            Measure::Harmonic => {
                let n = c.harmonic.unwrap_or(2);
                let h =
                    list.get(n - 1).ok_or(format!("harmonic {n} of {} Hz is over half the rate", p.hz))?;
                let mut r = number(over(h.0), over(floors[n - 1].max(least)), DFT)?;
                r.notes.push(("phase_deg", h.1.to_degrees()));
                Ok(r)
            }
            _ if list.len() < 2 => Err(format!("{} Hz has no harmonic under half the rate", p.hz)),
            Measure::Thd => {
                let all: Vec<f64> = list[1..].iter().map(|h| h.0).collect();
                number(over(together(&all)), over(together(&floors[1..]).max(least)), DFT)
            }
            Measure::EvenOdd => {
                let (even, odd) = measure::even_odd(&list);
                let own = |first: usize| {
                    let own: Vec<f64> = floors.iter().skip(first).step_by(2).copied().collect();
                    together(&own).max(least)
                };
                if odd <= own(2) {
                    return Err("its odd harmonics are under what can be read: there's no balance".into());
                }
                number(db(even / odd), db(own(1) / odd), DFT)
            }
            m => unreachable!("{m:?} isn't read off a tone"),
        }
    }

    /// The gain, phase or delay at a frequency.
    fn response(&mut self, c: &Check) -> Result<Reading, String> {
        let (hz, rate) = (c.at_hz.unwrap_or(1000.0), self.rate);
        let steady = self.gates.linear.ok && self.gates.time_invariant.ok;
        let method = match (c.measure, c.method) {
            (Measure::GroupDelay, _) => Method::Impulse,
            (_, Some(m)) => m,
            (_, None) if steady && c.at_dbfs.is_none() => Method::Impulse,
            (_, None) => Method::Stepped,
        };
        let too_quiet = |gain: f64| {
            (c.measure != Measure::Response && gain < NO_PHASE_DB)
                .then(|| format!("its gain there is {gain:.1} dB: a phase isn't read under {NO_PHASE_DB}"))
        };
        match method {
            Method::Impulse => {
                self.needs_impulse()?;
                let h = &self.gates.impulse;
                let r = measure::response(h, hz, rate);
                if let Some(why) = too_quiet(db(r.gain)) {
                    return Err(why);
                }
                match c.measure {
                    Measure::Phase => number(r.phase.to_degrees(), None, "impulse"),
                    Measure::GroupDelay => number(r.delay, None, "impulse-phase-slope"),
                    // What was still ringing when it stopped being listened to.
                    _ => {
                        let left: f64 = h[h.len() - h.len() / 10..].iter().map(|v| v.abs()).sum();
                        number(db(r.gain), db(left).max(self.gates.impulse_rel), "impulse")
                    }
                }
            }
            Method::Stepped => {
                let c = &Check { probe: Some(Probe::Tones), at_hz: Some(hz), ..c.clone() };
                if c.measure == Measure::Response {
                    return self.steady(c);
                }
                let p = self.place(c)?;
                let [x, y] = [&p.on.x, &p.on.y].map(|s| tone(s, hz, rate, p.from, p.len));
                if let Some(why) = too_quiet(db(y.0 / x.0)) {
                    return Err(why);
                }
                number(turn(y.1 - x.1), None, "stepped")
            }
            Method::Sweep if !(40.0..=16_000.0).contains(&hz) => Err(format!(
                "a sweep is read from 40 Hz to 16 kHz: at its ends it's out by decibels, at {hz} Hz"
            )),
            Method::Sweep => {
                if !self.gates.time_invariant.ok || !self.gates.mild {
                    return Err(format!(
                        "a sweep is for a process that's steady and linear within -40 dB, and this is {}, {}",
                        self.gates.linear.said, self.gates.time_invariant.said
                    ));
                }
                let read = match self.swept.take() {
                    Some(read) => read,
                    None => {
                        // The bench's sweep, without the mark an in-process run has no need of.
                        let top = LINEAR_DB.min(self.plan.ceiling_dbfs);
                        let sweep = Maker::new(rate, top).sweep(SWEEP_SECS, 0.0);
                        let on = self.play("the sweep".into(), || sweep.samples[sweep.body..].to_vec())?;
                        let d = deconvolve(&on.x[..sweep.parts[0].len], &on.y, SWEEP_SECS, rate);
                        (thirds(&d.linear, d.n, rate), on.rel)
                    }
                };
                let (gain, rel) = (read.0.iter().find(|(f, _)| *f == hz).map(|r| r.1), read.1);
                self.swept = Some(read);
                let gain = gain.ok_or(format!("a sweep is read on the third-octave centres, not {hz} Hz"))?;
                number(gain, rel, "sweep")
            }
        }
    }

    /// The knee fitted to the level steps.
    fn fit(&mut self, c: &Check) -> Result<Fit, String> {
        let mut curve = vec![];
        for d in (-80..=0).map(f64::from).filter(|d| *d <= self.plan.ceiling_dbfs) {
            let p = self.step_at(d, c)?;
            curve.push((d, db(tone(&p.on.y, p.hz, self.rate, p.from, p.len).0)));
        }
        let f = fit_knee(&curve).ok_or("the curve never bends down: there's no threshold")?;
        if f.worst > FIT_WITHIN_DB {
            return Err(format!("the curve isn't two lines and a join: {:.2} dB off the nearest", f.worst));
        }
        Ok(f)
    }

    /// The slow tone, one stretch of whole cycles from a crest.
    fn drawn(&mut self, c: &Check) -> Result<Drawn, String> {
        let (late, rate) = (self.late("a loop")?, self.rate);
        let (hz, dbfs) = (c.at_hz.unwrap_or(20.0), c.at_dbfs.unwrap_or(self.plan.ceiling_dbfs));
        let len = whole_cycles(hz, rate, 1).ok_or(format!("{hz} Hz has no whole number of cycles in 1 s"))?;
        let (lead, room) = (self.n(c.settle_secs.unwrap_or(SETTLE_SECS)), self.room());
        let on = self.play(format!("a loop of {hz} Hz at {dbfs} dBFS over {lead}"), || {
            // On past the stretch read, by as much as a process may be late, and a sample to close it.
            signal::loop_tone(hz, level(dbfs), lead, len + room + 1, rate)
        })?;
        let cut = |s: &[f64], at: usize| s[at..at + len + 1].to_vec();
        Ok(Drawn {
            x: cut(&on.x, lead),
            y: cut(&on.y, lead + late),
            cycles: (hz * len as f64 / rate as f64).round(),
            rel: on.rel,
        })
    }

    fn burst(&mut self, c: &Check) -> Result<Burst, String> {
        let (late, rate) = (self.late("a burst")?, self.rate);
        let hz = if c.on() == Probe::DcStep { 0.0 } else { c.at_hz.unwrap_or(1000.0) };
        let (lo, hi) = (c.from_dbfs.unwrap_or(-30.0), c.at_dbfs.unwrap_or(-6.0));
        let ((parts, start), room) = (self.parts(c, hz, lo, hi)?, self.room());
        let (loud, quiet) = (parts[1].len, parts[0].len);
        let on =
            self.play(format!("bursts of {hz} Hz, {lo} to {hi} dBFS over {loud} and {quiet}"), || {
                let mut x = if hz > 0.0 { sine(hz, 1.0, start, rate) } else { vec![1.0; start] };
                for p in &parts {
                    x[p.start..p.start + p.len].iter_mut().for_each(|v| *v *= level(p.db));
                }
                x.resize(start + room, 0.0);
                x
            })?;
        // No reading spans two levels; each is timed at the end of the samples it's from.
        let mut gain = vec![];
        for p in &parts {
            for (k, a) in measure::envelope(&on.y[late + p.start..][..p.len], hz, rate) {
                gain.push(((p.start as f64 + k + 1.0) / rate as f64, db(a) - p.db));
            }
        }
        Ok(Burst { signal: self.bursts(parts), gain, hz })
    }

    /// Quiet and loud, three times, and quiet: where each lies, and how long it all is.
    fn parts(&self, c: &Check, hz: f64, lo: f64, hi: f64) -> Result<(Vec<Part>, usize), String> {
        if lo >= hi {
            return Err(format!("a burst goes up: from_dbfs {lo} isn't under at_dbfs {hi}"));
        }
        let (loud, quiet) = (self.n(c.loud_secs.unwrap_or(0.5)), self.n(c.quiet_secs.unwrap_or(1.0)));
        let (mut parts, mut start) = (vec![], 0);
        for (db, len) in
            [(lo, quiet), (hi, loud), (lo, quiet), (hi, loud), (lo, quiet), (hi, loud), (lo, quiet)]
        {
            parts.push(Part { start, len, db, what: What::Tone { hz } });
            start += len;
        }
        Ok((parts, start))
    }

    fn bursts(&self, parts: Vec<Part>) -> Signal {
        Signal {
            name: "bursts".into(),
            rate: self.rate,
            ceiling_db: self.plan.ceiling_dbfs,
            samples: vec![],
            body: 0,
            parts,
        }
    }

    /// The mean gain over the 10 ms up to `at` samples.
    fn about(&self, gain: &[(f64, f64)], at: f64) -> f64 {
        let to = at / self.rate as f64;
        let near: Vec<f64> = gain.iter().filter(|g| g.0 > to - 0.010 && g.0 <= to).map(|g| g.1).collect();
        measure::dc(&near)
    }

    fn times(&mut self, c: &Check) -> Result<Reading, String> {
        let ess = c.on() == Probe::Ess;
        let Burst { signal: s, gain, hz } = if ess { self.ess(c)? } else { self.burst(c)? };
        let louder = c.measure != Measure::Release;
        let mut found = vec![];
        for (i, p) in s.parts.iter().enumerate().skip(1) {
            if (p.db > s.parts[i - 1].db) != louder {
                continue;
            }
            let (from, to) = (p.start as f64, (p.start + p.len) as f64);
            let (was, late, end) =
                (self.about(&gain, from), self.about(&gain, 0.25 * from + 0.75 * to), self.about(&gain, to));
            if c.measure == Measure::Overshoot {
                let inside = gain.iter().filter(|g| g.0 > from / s.rate as f64 && g.0 <= to / s.rate as f64);
                found.push(inside.fold(f64::MIN, |m, g| m.max(g.1)) - end);
                continue;
            }
            let t = if ess {
                moved::last_short_of(&gain, (from / s.rate as f64, to / s.rate as f64), was, end)
            } else {
                levels::time(&gain, &s, p)
            };
            let t = t.ok_or("the gain moved by less than 0.1 dB")?;
            // Three quarters of the way through it has to be there, or where it ends isn't known.
            if (late - end).abs() > 0.01 * (end - was).abs() {
                let which = if louder { "loud_secs" } else { "quiet_secs" };
                return Err(format!(
                    "still moving at the end, {:.2} dB in the last quarter: a longer {which}",
                    end - late
                ));
            }
            found.push(1000.0 * t);
        }
        let (mean, spread) = levels::mean_spread(&found);
        if c.measure == Measure::Overshoot {
            let mut r = number(mean, None, "envelope")?;
            r.notes.push(("spread", spread));
            return Ok(r);
        }
        if ess {
            let mut r = number(mean, 1.0, "ess-envelope")?;
            r.notes.push(("spread", spread));
            return Ok(r);
        }
        if hz > 0.0 && mean < 250.0 / hz {
            return Err(format!(
                "{mean:.3} ms is under a quarter cycle of {hz} Hz: a higher at_hz, or probe = \"dc-step\""
            ));
        }
        let mut r = number(mean, None, "63%-of-the-way")?;
        r.notes.push(("spread", spread));
        Ok(r)
    }

    /// A steady tone of a 48th of the rate, `SETTLE_SECS` more of it than is read.
    fn carrier(&mut self, c: &Check) -> Result<Rc<Played>, String> {
        let (rate, dbfs) = (self.rate, c.at_dbfs.unwrap_or(QUIET_DB));
        let (lead, n) = (self.n(SETTLE_SECS), self.n(c.secs.unwrap_or(8.0)));
        self.play(format!("a carrier at {dbfs} dBFS over {n}"), || {
            sine(rate as f64 / 48.0, level(dbfs), lead + n, rate)
        })
    }

    /// What goes up and down in a steady tone.
    fn moving(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, hop) = (self.rate, 48);
        let (hz, lead) = (rate as f64 / hop as f64, self.n(SETTLE_SECS));
        let on = self.carrier(c)?;
        let track = measure::track(&on.y[lead..], hz, rate, hop);
        let level_too = matches!(c.measure, Measure::TremoloRate | Measure::TremoloDepth);
        if track.iter().any(|t| db(t.0) < on.abs) {
            return Err("the tone goes away altogether".into());
        }
        let x = if level_too {
            track.iter().map(|t| db(t.0)).collect()
        } else {
            measure::cents(&track, hz, rate, hop)
        };
        let how = if level_too { "level-track" } else { "phase-track" };
        // Under this, dB or cents, it's the arithmetic that moves, or what a file rounded.
        let least = (level(on.rel) * if level_too { 87.0 } else { 1731.0 }).max(1e-6);
        let m = measure::modulation(&x, rate as f64 / hop as f64).filter(|m| m.depth > least);
        let wants_rate = matches!(c.measure, Measure::TremoloRate | Measure::VibratoRate);
        match (m, wants_rate) {
            (None, true) => Err("nothing moves".into()),
            (None, false) => number(0.0, least, how),
            (Some(m), true) if m.sure < 0.5 => {
                Err(format!("what moves isn't regular: a sine is {:.0}% of it", 100.0 * m.sure))
            }
            (Some(m), _) => {
                let mut r =
                    if wants_rate { number(m.rate, None, how)? } else { number(m.depth, least, how)? };
                r.notes.push(("sure", m.sure));
                Ok(r)
            }
        }
    }

    /// The worst product that isn't a harmonic, over the tones and levels asked for.
    fn aliasing(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, n) = (self.rate, self.n(0.2));
        let lead = self.n(c.settle_secs.unwrap_or(SETTLE_SECS));
        let top = self.plan.ceiling_dbfs;
        let tones = match c.at_hz {
            Some(hz) => vec![hz],
            None => [2e3, 3e3, 5e3, 7e3, 1e4, 1.2e4, 1.5e4, 1.8e4, 2e4]
                .into_iter()
                .filter(|f| *f < 0.46 * rate as f64)
                .collect(),
        };
        let levels = match c.at_dbfs {
            Some(d) => vec![d],
            None => [top, -12.0, -24.0].into_iter().filter(|d| *d <= top).collect(),
        };
        let mut worst: Option<(f64, [f64; 3], f64)> = None;
        for hz in tones {
            let hz = telling(hz, n, rate);
            for &d in &levels {
                let on = self.play(format!("a high tone of {hz} Hz at {d} dBFS over {lead}"), || {
                    sine(hz, level(d), lead + n, rate)
                })?;
                let y = &on.y[lead..];
                if db(tone(y, hz, rate, 0, n).0) <= on.abs {
                    return Err(format!("nothing came back of {hz} Hz at {d} dBFS"));
                }
                let below = c.below_hz.unwrap_or(rate as f64);
                let (ratio, at) = measure::worst_product_below(y, hz, rate, 0, below);
                if worst.is_none_or(|w| db(ratio) > w.0) {
                    worst = Some((db(ratio), [at, hz, d], on.rel));
                }
            }
        }
        let (value, [at, hz, d], floor) = worst.ok_or("no tone to play")?;
        let mut r = number(value, floor, "worst-product")?;
        r.notes = vec![("product_hz", at), ("input_hz", hz), ("input_dbfs", d)];
        Ok(r)
    }

    fn imd(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, len) = (self.rate, self.n(0.2));
        let (lead, dbfs) =
            (self.n(c.settle_secs.unwrap_or(SETTLE_SECS)), c.at_dbfs.unwrap_or(self.plan.ceiling_dbfs));
        let pair = if c.on() == Probe::TwinSmpte { signal::smpte } else { signal::ccif };
        let [low, high] = pair(level(dbfs));
        if high.0 >= rate as f64 / 2.0 {
            return Err(format!("{} Hz is over half the rate", high.0));
        }
        let on = self.play(format!("{} and {} Hz at {dbfs} dBFS over {lead}", low.0, high.0), || {
            signal::twin(low, high, lead + len, rate)
        })?;
        let two = [low.0, high.0].map(|f| tone(&on.y, f, rate, lead, len).0);
        let whole = (two[0] * two[0] + two[1] * two[1]).sqrt();
        if db(whole) <= on.abs {
            return Err("nothing of the two tones came back".into());
        }
        let made = products(&on.y, low.0, high.0, rate, lead, len);
        let of: Vec<_> = made.iter().filter(|p| c.at_hz.is_none_or(|f| f == p.0)).collect();
        if of.is_empty() {
            let at: Vec<String> = made.iter().map(|p| p.0.to_string()).collect();
            return Err(format!("no product is there: they're at {} Hz", at.join(", ")));
        }
        let sum = of.iter().map(|p| p.1 * p.1).sum::<f64>().sqrt();
        number(db(sum / whole), on.rel, DFT)
    }

    /// What's read off a sound as a whole.
    fn whole(&mut self, c: &Check) -> Result<Reading, String> {
        let (rate, dbfs) = (self.rate, c.at_dbfs.unwrap_or(QUIET_DB));
        let lead = self.n(c.settle_secs.unwrap_or(SETTLE_SECS));
        let n = lead + 3 * rate as usize;
        let (probe, hz) = (c.on(), c.at_hz.unwrap_or(1000.0));
        if c.at_hz.is_some() && probe != Probe::Tones {
            return Err("at_hz is for tones".into());
        }
        let on = self.play(format!("{probe:?} at {dbfs} dBFS, {hz} Hz, over {n}"), || match probe {
            Probe::Tones => sine(hz, level(dbfs), n, rate),
            Probe::Noise => signal::noise(n, level(dbfs), 31),
            _ => analyze_testkit::corpus::speech(110.0, level(dbfs), n as f64 / rate as f64, 0.2, rate, 3),
        })?;
        let y = &on.y[lead.min(on.y.len())..];
        let quiet = || format!("nothing came back over {:.0} dBFS", on.abs);
        match c.measure {
            Measure::Peak => number(db(measure::peak(y)), on.abs, "largest-sample"),
            Measure::TruePeak => {
                number(db(analyze_loudness::true_peak(y, rate)), on.abs, "bs.1770-true-peak")
            }
            Measure::Crest if db(measure::peak(y)) <= on.abs => Err(quiet()),
            Measure::Crest => number(db(measure::peak(y) / measure::rms(y)), None, "peak-over-rms"),
            _ => {
                let l = analyze_loudness::integrated(&[y], rate).sum;
                number(l.ok_or("under the gate, -70 LUFS")?, analyze_loudness::ABSOLUTE_GATE, "bs.1770-4")
            }
        }
    }

    fn stereo(&mut self, c: &Check) -> Result<Reading, String> {
        if !self.way.two() {
            return Err("it takes one channel: [process] says channels = 1".into());
        }
        let dbfs = c.at_dbfs.unwrap_or(QUIET_DB);
        let x = signal::noise(self.rate as usize, level(dbfs), 41);
        let [left, _, both, _] = signal::stereo_set(&x);
        let (what, l, r) = if c.measure == Measure::Crosstalk { left } else { both };
        let back = self.way.play(&format!("noise in stereo at {dbfs} dBFS: {what}"), &[&l, &r])?;
        let floor = back.abs;
        let [l, r] = [&back.y[0], &back.y[1]].map(|x| measure::rms(x));
        if db(l) <= floor {
            return Err("nothing came back in the left".into());
        }
        if c.measure == Measure::Crosstalk {
            return number(db(r / l), floor - db(l), "rms");
        }
        if db(r) <= floor {
            Err("nothing came back in the right".into())
        } else {
            number(db(l / r), None, "rms")
        }
    }

    /// One reading, or why there can't be one. `at` is where on a curve that's placed by its input.
    fn read(&mut self, c: &Check, at: f64) -> Result<Reading, String> {
        // Nothing is read off a process that gives back no number, but whether it does.
        if !self.gates.finite.ok && !c.measure.is_flag() {
            return Err(self.gates.finite.said.clone());
        }
        let rate = self.rate;
        match c.measure {
            Measure::Gain
            | Measure::Harmonic
            | Measure::Thd
            | Measure::ThdN
            | Measure::EvenOdd
            | Measure::Dc
            | Measure::StaticCurve => self.steady(c),
            Measure::Threshold | Measure::Ratio | Measure::Knee => {
                let f = self.fit(c)?;
                let mut r = match c.measure {
                    Measure::Threshold => number(f.threshold, None, "fit")?,
                    Measure::Knee => number(f.knee, None, "fit")?,
                    _ if f.ratio.is_infinite() => {
                        return Err("it's a limiter: no ratio. Expect its static_curve".into());
                    }
                    _ => number(f.ratio, None, "fit")?,
                };
                r.notes.push(("fit_within_db", f.worst));
                Ok(r)
            }
            Measure::Response | Measure::Phase | Measure::GroupDelay => self.response(c),
            Measure::Latency => number(self.gates.heard.clone()?, None, "impulse-peak"),
            Measure::Transfer => {
                let Drawn { x, y, .. } = self.drawn(c)?;
                let (v, apart) =
                    measure::transfer(&x, &y, at).ok_or(format!("the probe never passes {at}"))?;
                let mut r = number(v, None, "between-samples")?;
                r.notes.push(("apart", apart));
                Ok(r)
            }
            Measure::Hysteresis => {
                let Drawn { x, y, cycles, rel } = self.drawn(c)?;
                let (n, floor) = (x.len() - 1, LOOP_FLOOR.max(level(rel)));
                number(measure::loop_area(&x[..n], &y[..n]) / cycles, floor, "loop-area")
            }
            Measure::Imd => self.imd(c),
            Measure::Aliasing => self.aliasing(c),
            Measure::Attack | Measure::Release | Measure::Overshoot => self.times(c),
            Measure::TremoloRate | Measure::TremoloDepth | Measure::VibratoRate | Measure::VibratoDepth => {
                self.moving(c)
            }
            Measure::Peak | Measure::TruePeak | Measure::Crest | Measure::Loudness => self.whole(c),
            Measure::SelfNoise => {
                let lead = self.n(SETTLE_SECS);
                let on = self.play("silence".into(), || vec![0.0; lead + rate as usize])?;
                let y = &on.y[lead..];
                let a = c.weighting == Some(Weighting::A);
                let rms = if a { measure::rms_a(y, rate) } else { measure::rms(y) };
                // A full-scale sine's RMS is 0 dB, as every level here is.
                number(db(rms * 2f64.sqrt()), on.abs, if a { "rms-a-weighted" } else { "rms" })
            }
            Measure::Clicks => {
                let (hz, dbfs, n) =
                    (c.at_hz.unwrap_or(1000.0), c.at_dbfs.unwrap_or(QUIET_DB), 3 * rate as usize);
                let mut y = if c.on() == Probe::Silence {
                    self.play(format!("silence over {n}"), || vec![0.0; n])?.y.clone()
                } else {
                    self.play(format!("a faded tone of {hz} Hz at {dbfs} dBFS"), || {
                        signal::faded(sine(hz, level(dbfs), n, rate), rate as usize / 50)
                    })?
                    .y
                    .clone()
                };
                let loudest = measure::peak(&y);
                // One that moves the tone leaves much of it behind when it's taken out, over a click but under
                // 14 kHz: so there too, where it can be, in what came back as it is.
                let ticks = match c.on() {
                    Probe::Tones => measure::ticks(&y, rate).ok(),
                    _ => None,
                };
                // A steady tone taken out, so a click isn't hidden under it.
                if c.on() == Probe::Tones {
                    let (a, phase) = tone(&y, hz, rate, 0, n);
                    let w = std::f64::consts::TAU * hz / rate as f64;
                    y.iter_mut().enumerate().for_each(|(k, v)| *v -= a * libm::cos(w * k as f64 + phase));
                }
                let mut found = analyze_defects::find(&[&y], rate);
                found.retain(|d| db(d.peak) > CLICK_DB);
                let mut at: Vec<usize> = found.iter().map(|d| d.frame).collect();
                let mut unsure = None;
                if c.on() == Probe::Tones && y.iter().all(|v| v.is_finite()) {
                    let one = rate as usize / 200;
                    for t in ticks.iter().flat_map(|t| &t.found) {
                        if at.iter().all(|a| a.abs_diff(t.at) > one) {
                            at.push(t.at);
                        }
                    }
                    at.sort_unstable();
                    let sure = sure_to(&y, rate, ticks.as_ref());
                    if sure > loudest {
                        let (sure, loudest) = (db(sure), db(loudest));
                        unsure = Some(format!(
                            "a click as loud as what came out, {loudest:.1} dBFS, could be missed: only one of \
                             {sure:.1} is sure to be found"
                        ));
                    }
                }
                let mut r = number(at.len() as f64, None, "defects, ticks")?;
                r.unsure = unsure;
                if let Some(first) = at.first() {
                    r.notes.push(("first_at_sample", *first as f64));
                }
                Ok(r)
            }
            Measure::Crosstalk | Measure::Balance => self.stereo(c),
            Measure::Product => self.product(c),
            Measure::Bits => self.bits(c),
            Measure::Chatter => self.chatter(c),
            Measure::Notches => self.notches(),
            Measure::Wow | Measure::Flutter => self.wander(c),
            Measure::NoiseBand | Measure::Crackle => self.of_silence(c),
            Measure::Shift | Measure::Formant | Measure::Length => self.pitched(c),
            Measure::Loudest => self.loudest(),
            Measure::Side | Measure::FoldDown | Measure::Null => self.between(c),
            Measure::RepeatTime | Measure::RepeatLevel | Measure::Darkening | Measure::Tail => {
                self.echo(c, at)
            }
            Measure::Finite => flag(self.gates.finite.ok, "trials"),
            Measure::Linear => flag(self.gates.linear.ok, "superposition"),
            Measure::TimeInvariant => flag(self.gates.time_invariant.ok, "later"),
            Measure::Deterministic => flag(self.gates.deterministic.ok, "twice"),
            Measure::Blocks => {
                let (l, r) = (self.phrase(3), self.phrase(4));
                flag(self.way.blocks(&l, &r)?, "rig-blocks")
            }
            Measure::Linked => {
                let r = rate as usize;
                let x = rigs::burst(rate, r, r / 5, 3 * r / 5);
                flag(self.way.linked(&x)?, "rig-linked")
            }
        }
    }

    /// A second of speech, loud enough to move a compressor.
    fn phrase(&self, seed: u64) -> Vec<f64> {
        analyze_testkit::corpus::speech(110.0, level(-3.0), 1.0, 0.2, self.rate, seed)
    }
}

/// Radians as degrees, −180 to 180.
fn turn(radians: f64) -> f64 {
    let t = radians.to_degrees() / 360.0;
    360.0 * (t - t.round())
}
