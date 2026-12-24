//! Packs: what every unit of a kind should pass, each a spec of its own in `packs/` (assay's milestone 4,
//! begun 2026-12-23). A spec names one, `pack = "compressor"`, and states the unit's own figures in `[stated]`;
//! the pack's checks run with its own.
//!
//! In a pack, `"$ratio"` stands for the number stated by that name. One that's needed and isn't stated is
//! refused. A check whose number is neither is left out, and the report says which and why.
//!
//! A spec's check of the same thing at the same place takes the place of the pack's. One that's looser has to
//! say `why`.

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, json};
use toml::{Table, Value};

use crate::spec::{Check, Expect, Measure};

const TEXTS: [&str; 14] = [
    include_str!("packs/eq.toml"),
    include_str!("packs/compressor.toml"),
    include_str!("packs/deesser.toml"),
    include_str!("packs/limiter.toml"),
    include_str!("packs/expander.toml"),
    include_str!("packs/distortion.toml"),
    include_str!("packs/crush.toml"),
    include_str!("packs/echo.toml"),
    include_str!("packs/modulation.toml"),
    include_str!("packs/wear.toml"),
    include_str!("packs/pitch.toml"),
    include_str!("packs/width.toml"),
    include_str!("packs/synth.toml"),
    include_str!("packs/print.toml"),
];

/// How a spec says why a check of its own is looser than its pack's.
pub(crate) const WHY: &str = "with why = \"...\"";

/// A check a pack can have: of a process, or of a print.
pub(crate) trait Checked: Clone + PartialEq + DeserializeOwned {
    fn mark_from_pack(&mut self);
    /// What it reads and where, and nothing of what it's held to.
    fn place(&self) -> Self;
    fn has_why(&self) -> bool;
    /// Whether everything it lets by, `old` does.
    fn within(&self, old: &Self) -> bool;
    /// What it's held to, in words.
    fn held_to(&self) -> String;
}

impl Checked for Check {
    fn mark_from_pack(&mut self) {
        self.from_pack = true;
    }
    fn place(&self) -> Check {
        Check::place(self)
    }
    fn has_why(&self) -> bool {
        self.why.is_some()
    }
    fn within(&self, old: &Check) -> bool {
        within(&self.expect, &old.expect)
    }
    fn held_to(&self) -> String {
        serde_json::to_string(&self.expect).expect("plain data")
    }
}

/// A pack as it's written.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    schema: u32,
    pub name: String,
    pub about: String,
    /// Whether it's for a finished sound, a spec with a `[print]`, and not for a process.
    #[serde(default)]
    pub for_prints: bool,
    /// The ceiling where a spec doesn't say one.
    pub(crate) ceiling_dbfs: Option<f64>,
    /// What it asks for that no spec can check, since a setting has to move: a unit's own tests show it.
    #[serde(default)]
    pub by_hand: Vec<String>,
    #[serde(default)]
    states: Table,
    check: Vec<Table>,
}

/// A figure of the unit's own that a pack reads by.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    #[serde(skip)]
    pub name: String,
    pub about: String,
    #[serde(default)]
    pub needed: bool,
    /// What it is unless it's stated.
    pub default: Option<f64>,
}

/// A spec's pack, once its checks are in with the spec's.
#[derive(Clone, Debug, PartialEq)]
pub struct Packed {
    pub name: String,
    /// What was stated, and what was taken for what wasn't.
    pub stated: Map<String, serde_json::Value>,
    /// Each check that wasn't made, and why.
    pub left_out: Vec<(String, String)>,
    pub by_hand: Vec<String>,
}

impl Pack {
    pub fn all() -> Vec<Pack> {
        TEXTS.iter().map(|t| toml::from_str(t).expect("a pack is read by a test")).collect()
    }

    pub fn named(name: &str) -> Result<Pack, String> {
        let all = Pack::all();
        let names: Vec<String> = all.iter().map(|p| p.name.clone()).collect();
        all.into_iter()
            .find(|p| p.name == name)
            .ok_or_else(|| format!("pack = \"{name}\": there's no such pack. There's {}", names.join(", ")))
    }

    /// The one with that name, for a spec of a print or of a process.
    pub(crate) fn of(name: &str, print: bool) -> Result<Pack, String> {
        let pack = Pack::named(name)?;
        let kind = |print| if print { "a finished sound, a spec with [print]" } else { "a process" };
        if pack.for_prints == print {
            return Ok(pack);
        }
        let of = |p: &Pack| p.for_prints == print;
        let names: Vec<String> = Pack::all().into_iter().filter(of).map(|p| p.name).collect();
        let (is, isnt) = (kind(!print), kind(print));
        Err(format!("pack = \"{name}\" is for {is}. For {isnt} there's {}", names.join(", ")))
    }

    /// What a spec may state for it, in its own order of need: those it can't do without first.
    pub fn states(&self) -> Vec<State> {
        let read = |(name, v): (&String, &Value)| State {
            name: name.clone(),
            ..v.clone().try_into().expect("a pack's states are read by a test")
        };
        let mut all: Vec<State> = self.states.iter().map(read).collect();
        all.sort_by_key(|s| !s.needed);
        all
    }

    /// Its checks as they're written, `$` and all: what each measures, where, and what's expected. A spec's
    /// own takes the place of one that says the same of where.
    pub fn checks(&self) -> Vec<(String, String, String)> {
        let of = |c: &Table| {
            let put = |k: &str| c.get(k).map(|v| v.to_string()).unwrap_or_default();
            let place = c.iter().filter(|(k, _)| !["measure", "expect"].contains(&k.as_str()));
            let place: Vec<String> = place.map(|(k, v)| format!("{k} = {v}")).collect();
            (put("measure").replace('"', ""), place.join(", "), put("expect"))
        };
        self.check.iter().map(of).collect()
    }

    /// Its checks with `stated` in them, those of `own` in the place of the ones they stand for, and the
    /// rest of `own` after. `why` is how whoever wrote them would say why, for the one that has to and doesn't.
    pub(crate) fn with<C: Checked>(
        &self,
        stated: &Table,
        own: Vec<C>,
        why: &str,
    ) -> Result<(Vec<C>, Packed), String> {
        let states = self.states();
        if let Some(k) = stated.keys().find(|k| !states.iter().any(|s| s.name == **k)) {
            let names: Vec<&str> = states.iter().map(|s| s.name.as_str()).collect();
            if names.is_empty() {
                return Err(format!("[stated]: {} takes nothing: leave it out", self.name));
            }
            return Err(format!("[stated]: {} has no use for {k}. It takes {}", self.name, names.join(", ")));
        }
        let mut known = stated.clone();
        for s in &states {
            if known.contains_key(&s.name) {
                continue;
            }
            match s.default {
                Some(v) => drop(known.insert(s.name.clone(), Value::Float(v))),
                None if s.needed => {
                    return Err(format!("[stated]: {} needs {}: {}", self.name, s.name, s.about));
                }
                None => {}
            }
        }
        let mut own: Vec<Option<C>> = own.into_iter().map(Some).collect();
        let (mut checks, mut left_out) = (vec![], vec![]);
        for c in &self.check {
            let measure = c["measure"].as_str().unwrap_or_default().to_string();
            let mut missing = vec![];
            let filled = fill(&Value::Table(c.clone()), &known, &mut missing);
            if let Some(name) = missing.first() {
                let about = &states.iter().find(|s| s.name == *name).expect("a test reads each").about;
                left_out.push((measure, format!("{name} isn't stated: {about}")));
                continue;
            }
            let said =
                |e: toml::de::Error| format!("[stated], for {}'s {measure}: {}", self.name, e.message());
            let mut check: C = filled.try_into().map_err(said)?;
            check.mark_from_pack();
            // All that are of this one stand for it together: two tones, say, for its one.
            let mut took = false;
            for o in own.iter_mut().filter(|o| o.as_ref().is_some_and(|o| o.place() == check.place())) {
                let o = o.take().expect("only those that are there");
                if !o.has_why() && !o.within(&check) {
                    let was = check.held_to();
                    return Err(format!(
                        "{measure}: it's looser than {}'s, {was}: say why, {why}",
                        self.name
                    ));
                }
                checks.push(o);
                took = true;
            }
            if !took {
                checks.push(check);
            }
        }
        checks.extend(own.into_iter().flatten());
        let known = known.into_iter().map(|(k, v)| (k, json!(v))).collect();
        Ok((
            checks,
            Packed { name: self.name.clone(), stated: known, left_out, by_hand: self.by_hand.clone() },
        ))
    }
}

impl Packed {
    /// What it didn't check, a line each.
    pub fn lines(&self) -> Vec<String> {
        let left = self.left_out.iter().map(|(m, why)| format!("left out {m}: {why}"));
        left.chain(self.by_hand.iter().map(|b| format!("not checked: {b}"))).collect()
    }
}

/// Every `"$name"` in `v` as what's known by it, and the names of those that aren't.
fn fill(v: &Value, known: &Table, missing: &mut Vec<String>) -> Value {
    match v {
        Value::String(s) => match s.strip_prefix('$') {
            Some(name) => known.get(name).cloned().unwrap_or_else(|| {
                missing.push(name.to_string());
                v.clone()
            }),
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|v| fill(v, known, missing)).collect()),
        Value::Table(t) => {
            Value::Table(t.iter().map(|(k, v)| (k.clone(), fill(v, known, missing))).collect())
        }
        _ => v.clone(),
    }
}

/// Whether everything `new` lets by, `old` does.
pub(crate) fn within(new: &Expect, old: &Expect) -> bool {
    let ends = |e: &Expect| match e {
        Expect::Near { value, tol } => Some((value - tol, value + tol)),
        Expect::Range { min, max } => Some((*min, *max)),
        _ => None,
    };
    let inside = |(a, b): (f64, f64), (lo, hi): (f64, f64)| {
        // A tolerance and a value added round apart.
        let hair = 1e-9 * (1.0 + a.abs().min(b.abs()));
        a >= lo - hair && b <= hi + hair
    };
    match (new, old) {
        (Expect::Curve(new), Expect::Curve(old)) => old.iter().all(|o| {
            new.iter().any(|n| {
                n.at == o.at && inside((n.value - n.tol, n.value + n.tol), (o.value - o.tol, o.value + o.tol))
            })
        }),
        (Expect::Holds(new), Expect::Holds(old)) => new == old,
        _ => ends(new).zip(ends(old)).is_some_and(|(n, o)| inside(n, o)),
    }
}

/// What a file can't show, whatever the process.
pub(crate) fn in_process_only(m: Measure) -> bool {
    matches!(m, Measure::Blocks | Measure::Linked)
}

#[cfg(test)]
mod kinds_tests;
#[cfg(test)]
mod tests;
