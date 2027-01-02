//! A spec kept beside its unit, and the unit set by what the spec says (2026-12-24 in `dsp-mod`'s tests, here
//! 2027-01-02, for `dsp-drive`'s and `dsp-crush`'s too).

use std::io;
use std::path::Path;

use dsp_control::Control;

use crate::spec::Plan;

/// A unit's controls, as its specs name them.
pub struct Dials<S: 'static> {
    /// What a recipe calls the unit: `drive`.
    pub unit: &'static str,
    pub controls: &'static [Control],
    /// Sets one by its id: false if there's none such.
    pub put: fn(&mut S, &str, f64) -> bool,
}

impl<S: Default> Dials<S> {
    /// A spec, and its unit's settings. Those are in the comment it opens with, a line each as a recipe would have
    /// them, `# vibrato.depth = 30 cents`, and the rest at their defaults: so what a spec says is what's run.
    /// Refused if it says none, or one that the unit hasn't got or can't be set to.
    pub fn spec(&self, text: &str) -> Result<(Plan, S), String> {
        let (mut s, mut any) = (S::default(), false);
        for line in text.lines().map_while(|l| l.strip_prefix('#')) {
            let of = line.trim().strip_prefix(self.unit).and_then(|l| l.strip_prefix('.')?.split_once(" = "));
            if let Some((id, words)) = of {
                s = self.with(s, id, words)?;
                any = true;
            }
        }
        if !any {
            let unit = self.unit;
            return Err(format!(
                "it doesn't say what its {unit} is set to: # {unit}.CONTROL = VALUE, at its top"
            ));
        }
        Ok((Plan::from_toml(text)?, s))
    }

    /// `s` with one control set, in a recipe's words.
    pub fn with(&self, mut s: S, id: &str, words: &str) -> Result<S, String> {
        let name = format!("{}.{id}", self.unit);
        let c = dsp_control::find(self.controls, id).ok_or_else(|| format!("there's no {name}"))?;
        if (self.put)(&mut s, id, c.read(&name, words)?) { Ok(s) } else { Err(format!("there's no {name}")) }
    }
}

/// The specs in `dir` that aren't in `run`, and those of `run` that aren't in `dir`, by their names without
/// `.toml`: none, if a crate's tests run each.
pub fn not_run(dir: impl AsRef<Path>, run: &[&str]) -> io::Result<Vec<String>> {
    let mut there = vec![];
    for f in std::fs::read_dir(dir)? {
        there.extend(f?.path().file_stem().map(|s| s.to_string_lossy().into_owned()));
    }
    let gone = run.iter().filter(|r| !there.iter().any(|t| t == *r)).map(|r| r.to_string());
    let mut odd: Vec<String> = gone.collect();
    odd.extend(there.iter().filter(|t| !run.contains(&t.as_str())).cloned());
    odd.sort();
    Ok(odd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dsp_control::{Kind, Scale, Unit};

    #[derive(Debug, Default, PartialEq)]
    struct Settings {
        drive: f64,
    }

    const DIALS: Dials<Settings> = Dials {
        unit: "grit",
        controls: &[Control {
            id: "drive",
            short: "DRIVE",
            long: "How hard",
            kind: Kind::Value {
                lo: 0.0,
                hi: 30.0,
                scale: Scale::Linear,
                fine: 0.5,
                coarse: 3.0,
                unit: Unit::Db,
            },
            default: 0.0,
            detent: 0.0,
        }],
        put: |s, id, v| {
            s.drive = v;
            id == "drive"
        },
    };
    const REST: &str = "schema = 1\nname = \"x\"\nrate = 48000\n[[check]]\nmeasure = \"finite\"\nexpect = { holds = true }\n";

    #[test]
    fn a_unit_is_set_as_its_spec_says() {
        let (plan, s) = DIALS
            .spec(&format!("# A grit. grit.drive = 3 dB isn't a line.\n#\n# grit.drive = 20 dB\n{REST}"))
            .unwrap();
        assert_eq!((plan.name.as_str(), s), ("x", Settings { drive: 20.0 }));
        for (top, why) in [
            ("# A grit.\n", "it doesn't say what its grit is set to"),
            ("# grit.tone = 3\n", "there's no grit.tone"),
            ("# grit.drive = 40 dB\n", "grit.drive = 40 dB is over the most"),
            // Only its heading is read.
            ("schema = 1\n# grit.drive = 3 dB\n", "it doesn't say"),
        ] {
            let said = DIALS.spec(&format!("{top}{REST}")).unwrap_err();
            assert!(said.starts_with(why), "{said}");
        }
    }

    #[test]
    fn a_spec_thats_not_run_is_named() {
        let dir = core_scratch::Scratch::new("probe-dials");
        for name in ["a.toml", "b.toml"] {
            std::fs::write(dir.path().join(name), "").unwrap();
        }
        assert_eq!(not_run(dir.path(), &["b", "a"]).unwrap(), [""; 0]);
        assert_eq!(not_run(dir.path(), &["a", "c"]).unwrap(), ["b", "c"]);
        assert!(not_run(dir.path().join("none"), &[]).is_err());
    }
}
