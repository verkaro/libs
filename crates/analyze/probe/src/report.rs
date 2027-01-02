//! What a run found: a verdict for each check, and the whole as JSON.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Serialize, Serializer};
use serde_json::{Map, Value, json};

use crate::print::{PrintCheck, Printed};
use crate::spec::{Check, Expect, Mark, Point, Process, word};
use crate::{Gates, Packed};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Pass,
    Fail,
    /// The number can't be trusted here: change what's played, not the process.
    Invalid,
    /// Only read: nothing was expected of it ([`Plan::reading`](crate::Plan::reading)).
    Read,
}

/// What was read at one place.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Reading {
    pub got: Got,
    pub method: &'static str,
    /// What else there is to say: where the worst was, how far the repeats spread.
    pub notes: Vec<(&'static str, f64)>,
    /// Everything it counted: where, seconds, and what's there.
    pub places: Vec<(f64, f64)>,
    /// Why it can't be trusted, unless it's over what's allowed already: there could be more of it.
    pub unsure: Option<String>,
}

impl Reading {
    pub fn new(got: Got, method: &'static str) -> Reading {
        Reading { got, method, notes: vec![], places: vec![], unsure: None }
    }
}

/// The most places a report lists: over that it says how many it left out.
const PLACES: usize = 200;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Got {
    /// The value, and the least it could have been trusted at.
    Number(f64, Option<f64>),
    Flag(bool),
}

/// A check, of what's played through a process or of a finished sound.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    Process(Check),
    Print(PrintCheck),
}

impl Asked {
    pub fn expect(&self) -> &Expect {
        match self {
            Asked::Process(c) => &c.expect,
            Asked::Print(c) => &c.expect,
        }
    }

    /// The measure's unit.
    pub fn unit(&self) -> &'static str {
        match self {
            Asked::Process(c) => c.measure.unit(),
            Asked::Print(c) => c.measure.unit(),
        }
    }

    fn name(&self) -> String {
        match self {
            Asked::Process(c) => word(c.measure),
            Asked::Print(c) => word(c.measure),
        }
    }

    fn is_packs(&self) -> bool {
        match self {
            Asked::Process(c) => c.from_pack,
            Asked::Print(c) => c.from_pack,
        }
    }

    /// Where it was read, in words.
    fn place(&self) -> String {
        match self {
            Asked::Process(c) => [(c.at_hz, "Hz"), (c.at_dbfs, "dBFS")]
                .into_iter()
                .filter_map(|(at, unit)| at.map(|v| format!(" at {v} {unit}")))
                .collect(),
            Asked::Print(c) => c.place(),
        }
    }

    /// As it was asked.
    fn json(&self) -> Map<String, Value> {
        let asked = match self {
            Asked::Process(c) => serde_json::to_value(c),
            Asked::Print(c) => serde_json::to_value(c),
        };
        match asked {
            Ok(Value::Object(m)) => m,
            _ => unreachable!("a check is an object"),
        }
    }
}

/// One check's result.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    /// The check, or `None` for a rig a test added ([`Report::rig`]).
    pub check: Option<Asked>,
    /// The measure's name, or the rig's.
    pub name: String,
    pub verdict: Verdict,
    /// What was read; of a curve, at the point furthest out of its tolerance.
    pub value: Option<f64>,
    pub floor: Option<f64>,
    /// Why it's invalid, or what a rig found.
    pub reason: Option<String>,
    /// A curve's points: where, what was read, and the verdict there.
    pub points: Vec<(f64, Option<f64>, Verdict)>,
    holds: Option<bool>,
    method: Option<&'static str>,
    notes: Vec<(&'static str, f64)>,
    /// Where each thing it counted is, seconds, and what it is there: a tick's level, a gap's length.
    pub places: Vec<(f64, f64)>,
}

/// How a number under its own floor, or not, meets a range. Under it all that's known is that it's no
/// higher than the floor.
pub(crate) fn judge(value: f64, floor: Option<f64>, min: f64, max: f64) -> Verdict {
    match floor {
        Some(f) if value <= f => {
            if f < min {
                Verdict::Fail
            } else if min == f64::NEG_INFINITY && f <= max {
                Verdict::Pass
            } else {
                Verdict::Invalid
            }
        }
        _ if value >= min && value <= max => Verdict::Pass,
        _ => Verdict::Fail,
    }
}

impl Outcome {
    /// The check judged by what was read at each place it asks for: `Err` is why it couldn't be.
    pub(crate) fn of(check: Asked, readings: Vec<(Option<Point>, Result<Reading, String>)>) -> Outcome {
        let mut out = Outcome {
            name: check.name(),
            verdict: Verdict::Pass,
            value: None,
            floor: None,
            reason: None,
            points: vec![],
            holds: None,
            method: None,
            notes: vec![],
            places: vec![],
            check: None,
        };
        let expected = check.expect();
        let under = |floor: f64| format!("under the least this can read, {floor:.1}");
        // The reading shown is the worst: a fail, then an invalid, then the furthest from the middle.
        let mut shown: Option<(u8, f64)> = None;
        for (point, reading) in readings {
            let (rank, far, reason, reading) = match reading {
                Err(why) => (Verdict::Invalid, 0.0, Some(why), None),
                Ok(r) => match (&r.got, expected) {
                    (Got::Flag(is), Expect::Holds(want)) => {
                        (if is == want { Verdict::Pass } else { Verdict::Fail }, 0.0, None, Some(r))
                    }
                    (Got::Number(v, _), _) if !v.is_finite() => {
                        (Verdict::Invalid, 0.0, Some(format!("it reads {v}")), None)
                    }
                    (Got::Flag(_), Expect::Read(_)) => (Verdict::Read, 0.0, None, Some(r)),
                    (Got::Number(v, floor), Expect::Read(_)) => match floor {
                        Some(f) if v <= f => (Verdict::Invalid, 0.0, Some(under(*f)), Some(r)),
                        _ => (Verdict::Read, 0.0, None, Some(r)),
                    },
                    (Got::Number(v, floor), expect) => {
                        let (min, max) = match (expect, point) {
                            (_, Some(p)) => (p.value - p.tol, p.value + p.tol),
                            (Expect::Near { value, tol }, _) => (value - tol, value + tol),
                            (Expect::Range { min, max }, _) => (*min, *max),
                            _ => (f64::NAN, f64::NAN),
                        };
                        // Under one reading there's the next channel's: the worst is the furthest out.
                        let far =
                            point.map_or((v - max).max(min - v), |p| (v - p.value).abs() / p.tol.max(1e-12));
                        let (verdict, why) = match (&r.unsure, judge(*v, *floor, min, max)) {
                            (Some(why), _) if *v <= max => (Verdict::Invalid, Some(why.clone())),
                            (_, Verdict::Invalid) => (Verdict::Invalid, Some(under(floor.unwrap_or(0.0)))),
                            (_, verdict) => (verdict, None),
                        };
                        (verdict, far, why, Some(r))
                    }
                    (Got::Flag(_), _) => (Verdict::Invalid, 0.0, Some("not a number".into()), None),
                },
            };
            let number = reading.as_ref().and_then(|r| match r.got {
                Got::Number(v, _) => Some(v),
                Got::Flag(_) => None,
            });
            if let Some(p) = point {
                out.points.push((p.at, number, rank));
            }
            let rated = (rank as u8, far);
            let worse = |was: (u8, f64)| {
                let order = |v: u8| [0, 2, 1, 0][v as usize];
                (order(rated.0), rated.1) > (order(was.0), was.1)
            };
            if shown.is_none_or(worse) {
                shown = Some(rated);
                (out.verdict, out.reason, out.value) = (rank, reason, number);
                (out.floor, out.holds, out.method, out.notes) = (None, None, None, vec![]);
                out.places.clear();
                if let Some(p) = point {
                    out.notes.push(("at", p.at));
                }
                if let Some(r) = reading {
                    match r.got {
                        Got::Number(_, floor) => out.floor = floor,
                        Got::Flag(is) => out.holds = Some(is),
                    }
                    out.method = Some(r.method);
                    out.notes.extend(r.notes);
                    out.places = r.places;
                }
            }
        }
        // Many readings and nothing expected: none of them is the one to show, and one that couldn't be
        // read doesn't spoil the others.
        if matches!(expected, Expect::Read(_)) && !out.points.is_empty() {
            out.notes.clear();
            (out.value, out.floor) = (None, None);
            if out.points.iter().any(|p| p.2 == Verdict::Read) {
                (out.verdict, out.reason) = (Verdict::Read, None);
            }
        }
        out.check = Some(check);
        out
    }

    /// What else was read with the value, by its name in the report.
    pub(crate) fn note(&self, what: &str) -> Option<f64> {
        self.notes.iter().find(|n| n.0 == what).map(|n| n.1)
    }

    /// Whether it's so, for what's so or isn't.
    pub(crate) fn holds(&self) -> Option<bool> {
        self.holds
    }

    /// One line, for a test's output: `fail   thd at -6 dBFS: -41.2 dB, expected …`.
    pub fn line(&self) -> String {
        let mut s = format!("{:<7} {}", word(self.verdict), self.name);
        let Some(c) = &self.check else {
            return s + &self.reason.as_ref().map(|r| format!(": {r}")).unwrap_or_default();
        };
        s += &format!("{}: ", c.place());
        s += &match (self.value, self.holds) {
            (Some(v), _) => format!("{v:.6} {}", c.unit()),
            (_, Some(is)) => format!("{is}"),
            _ => match self.points.iter().filter(|p| p.2 == Verdict::Read).count() {
                0 => "nothing read".into(),
                n => format!("read at {n} places of {}, in {}", self.points.len(), c.unit()),
            },
        };
        for (what, v) in &self.notes {
            s += &format!(", {what} {}", (v * 1e4).round() / 1e4);
        }
        if !matches!(c.expect(), Expect::Read(_)) {
            s += &format!("; expected {}", serde_json::to_string(c.expect()).expect("plain data"));
        }
        if let Some(r) = &self.reason {
            s += &format!(" ({r})");
        }
        s
    }

    fn json(&self, n: usize) -> Value {
        let mut m = Map::new();
        m.insert("n".into(), json!(n));
        // The check as it was asked, its expectation after what was read.
        let mut asked = match &self.check {
            Some(c) => c.json(),
            None => Map::from_iter([("rig".to_string(), json!(self.name))]),
        };
        let expect = asked.shift_remove("expect").filter(|e| e.as_object().is_some_and(|e| !e.is_empty()));
        let why = asked.shift_remove("why");
        m.extend(asked);
        let mut put = |k: &str, v: Option<Value>| {
            if let Some(v) = v {
                m.insert(k.into(), v);
            }
        };
        put("value", self.value.map(|v| json!(v)).or(self.holds.map(|h| json!(h))));
        for (k, v) in &self.notes {
            put(k, Some(json!(v)));
        }
        put("unit", self.check.as_ref().map(Asked::unit).filter(|u| !u.is_empty()).map(|u| json!(u)));
        put("method", self.method.map(|v| json!(v)));
        put("floor", self.floor.map(|v| json!(v)));
        put("valid", self.check.is_some().then(|| json!(self.verdict != Verdict::Invalid)));
        put("reason", self.reason.as_ref().map(|v| json!(v)));
        if !self.points.is_empty() {
            let points = self.points.iter().map(|(at, got, v)| json!([at, got, v]));
            put("points", Some(points.collect()));
        }
        if !self.places.is_empty() {
            put(
                "places",
                Some(self.places.iter().take(PLACES).map(|(at, what)| json!([at, what])).collect()),
            );
        }
        let more = self.places.len().saturating_sub(PLACES);
        put("places_left_out", (more > 0).then(|| json!(more)));
        put("expect", expect);
        put("why", why);
        put("from_pack", self.check.as_ref().is_some_and(Asked::is_packs).then(|| json!(true)));
        put("verdict", Some(json!(self.verdict)));
        Value::Object(m)
    }
}

/// What the probes went through.
#[derive(Clone, Debug, PartialEq)]
pub struct Ran {
    /// How they did: `in-process`, `by-command` or `by-files`.
    pub way: &'static str,
    pub process: Process,
    pub gates: Gates,
}

/// What was judged.
#[derive(Clone, Debug, PartialEq)]
pub enum Judged {
    Process(Box<Ran>),
    Print(Box<Printed>),
}

/// A run, or a finished sound judged: what it's of, and every check's outcome in the plan's order.
#[derive(Clone, Debug, PartialEq)]
pub struct Report {
    pub name: String,
    pub rate: u32,
    pub of: Judged,
    /// The spec's pack, with what of it wasn't checked.
    pub pack: Option<Packed>,
    pub outcomes: Vec<Outcome>,
    /// What whoever ran it has to say of the run, put in the report after `engine`: a tool's version, the
    /// spec's file.
    pub also: Map<String, Value>,
}

impl Report {
    /// What the probes went through; `None` for a finished sound.
    pub fn ran(&self) -> Option<&Ran> {
        match &self.of {
            Judged::Process(ran) => Some(ran),
            Judged::Print(_) => None,
        }
    }

    /// What the process was found not to be, in words.
    pub fn is_not(&self) -> Vec<String> {
        let gates = self.ran().map(|r| r.gates.list()).unwrap_or_default();
        gates.into_iter().filter(|(_, g)| !g.ok).map(|(n, g)| format!("not {n}: {}", g.said)).collect()
    }

    /// What a rig found, put in with the checks: a held key's, say, which needs a setting to move and
    /// so can't be a spec's (`rigs::try_held_key`'s [`check`](analyze_testkit::rigs::Held::check)).
    pub fn rig(&mut self, name: &str, found: Result<(), String>) {
        self.outcomes.push(Outcome {
            check: None,
            name: name.to_string(),
            verdict: if found.is_ok() { Verdict::Pass } else { Verdict::Fail },
            value: None,
            floor: None,
            reason: found.err(),
            points: vec![],
            holds: None,
            method: None,
            notes: vec![],
            places: vec![],
        });
    }

    pub fn count(&self, v: Verdict) -> usize {
        self.outcomes.iter().filter(|o| o.verdict == v).count()
    }

    /// 0 if every check passed, 1 if one failed, 2 if none failed but one was invalid.
    pub fn exit_code(&self) -> u8 {
        match (self.count(Verdict::Fail), self.count(Verdict::Invalid)) {
            (0, 0) => 0,
            (0, _) => 2,
            _ => 1,
        }
    }

    /// The names of the checks that didn't pass, so a test can hold a broken unit to being found out by
    /// the right one.
    pub fn not_passed(&self) -> Vec<&str> {
        let bad = |o: &&Outcome| matches!(o.verdict, Verdict::Fail | Verdict::Invalid);
        self.outcomes.iter().filter(bad).map(|o| o.name.as_str()).collect()
    }

    /// For a test: panics with every check that didn't pass, and what the process was found to be.
    pub fn must_pass(&self) {
        if self.exit_code() != 0 {
            let bad = self.outcomes.iter().filter(|o| o.verdict != Verdict::Pass);
            let lines: Vec<String> = bad.map(Outcome::line).collect();
            panic!("{} at {}\n{}\n{}", self.name, self.rate, lines.join("\n"), self.is_not().join("\n"));
        }
    }

    /// For a test of a unit that's wrong on purpose: panics unless it was found out by `by`, the name of a check. Not
    /// only that it doesn't pass: a check that can't be trusted has found nothing.
    pub fn must_fail(&self, by: &str) {
        let failed = self.outcomes.iter().any(|o| o.name == by && o.verdict == Verdict::Fail);
        assert!(failed, "{} at {}: not by its {by}, but {:?}", self.name, self.rate, self.not_passed());
    }

    /// The report, `schema` 1: a field may be added, never renamed.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a report is plain data") + "\n"
    }

    /// Kept as a new file in `dir`, `stem-NNN.json`, never over one.
    pub fn write(&self, dir: impl AsRef<Path>, stem: &str) -> io::Result<PathBuf> {
        let (path, mut f) = core_keep::numbered(dir, stem, "json")?;
        f.write_all(self.to_json().as_bytes())?;
        f.sync_all()?;
        Ok(path)
    }
}

impl Ran {
    fn json(&self) -> Value {
        let gates = self.gates.list();
        let ok: Map<String, Value> = gates.iter().map(|(n, g)| (n.to_string(), json!(g.ok))).collect();
        let said: Map<String, Value> = gates.iter().map(|(n, g)| (n.to_string(), json!(g.said))).collect();
        let mut process = Map::from_iter([("way".to_string(), json!(self.way))]);
        if self.way != "in-process" {
            if !self.process.command.is_empty() {
                process.insert("command".into(), json!(self.process.command));
            }
            process.insert("mark".into(), json!(self.process.mark));
        }
        // By the spec's word and not by the mark, and so not found.
        if self.process.mark == Mark::Off {
            process.insert("latency_declared".into(), json!(true));
        }
        process.insert("latency_samples".into(), json!(self.gates.samples));
        process.insert("gates".into(), json!(ok));
        process.insert("gates_said".into(), json!(said));
        process.into()
    }
}

impl Serialize for Report {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let checks: Vec<Value> = self.outcomes.iter().enumerate().map(|(i, o)| o.json(i + 1)).collect();
        let mut summary = Map::new();
        for v in [Verdict::Pass, Verdict::Fail, Verdict::Invalid, Verdict::Read] {
            if v != Verdict::Read || self.count(v) > 0 {
                summary.insert(word(v), json!(self.count(v)));
            }
        }
        let mut all =
            Map::from_iter([("schema".to_string(), json!(1)), ("engine".into(), json!(crate::ENGINE))]);
        all.extend(self.also.clone());
        all.insert("name".into(), json!(self.name));
        all.insert("rate".into(), json!(self.rate));
        match &self.of {
            Judged::Process(ran) => all.insert("process".into(), ran.json()),
            Judged::Print(print) => all.insert("print".into(), print.json(self.rate)),
        };
        if let Some(p) = &self.pack {
            let left: Vec<Value> =
                p.left_out.iter().map(|(m, why)| json!({ "measure": m, "why": why })).collect();
            let pack = json!({ "name": p.name, "stated": p.stated, "left_out": left, "by_hand": p.by_hand });
            all.insert("pack".into(), pack);
        }
        all.insert("checks".into(), checks.into());
        all.insert("summary".into(), summary.into());
        all.serialize(s)
    }
}
