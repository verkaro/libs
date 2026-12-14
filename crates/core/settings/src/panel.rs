//! A whole panel as a file (2026-12-14, for mogi and the string ensemble engine): every knob's
//! dial and every switch's position, in sections as the panel has them, in the same TOML family
//! as a detented snapshot.
//!
//! ```toml
//! schema = 1
//! [osc1]
//! range = "16"
//! wave = "saw"
//! [filter]
//! cutoff = 3.5
//! keyboard = [true, false]
//! ```
//!
//! The values are dial positions, so a file written by hand from a photo of a panel works. Read
//! strictly: an unknown section or key, a value of the wrong kind or off its range, is refused
//! with words that say where. A key left out is its default, since a panel always has every knob
//! somewhere.
//!
//! An ID is the SHA-256 of every value, a knob's rounded to its step, so two panels that differ
//! by less than a step are the same sound.
//!
//! The player describes its panel as a list of [`Field`]s; this crate knows nothing of what
//! they mean.

use crate::Error;
use sha2::{Digest, Sha256};

/// The panel file's versions read.
pub const SCHEMA: i64 = 1;

/// One knob, switch or row of switches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Field {
    pub section: &'static str,
    pub key: &'static str,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// A dial from `lo` to `hi`; two within `step` of each other sound alike.
    Number { lo: f64, hi: f64, step: f64, default: f64 },
    /// A switch of named positions.
    Word { positions: &'static [&'static str], default: usize },
    /// One on/off switch.
    Toggle { default: bool },
    /// A row of on/off switches under one name.
    Flags { default: &'static [bool] },
}

/// A field's setting.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    /// The position's index.
    Word(usize),
    Toggle(bool),
    Flags(Vec<bool>),
}

/// Every field's default, in the list's order.
pub fn defaults(fields: &[Field]) -> Vec<Value> {
    fields
        .iter()
        .map(|f| match f.kind {
            Kind::Number { default, .. } => Value::Number(default),
            Kind::Word { default, .. } => Value::Word(default),
            Kind::Toggle { default } => Value::Toggle(default),
            Kind::Flags { default } => Value::Flags(default.to_vec()),
        })
        .collect()
}

/// A panel file's values, one for each of `fields`, in their order.
pub fn parse(text: &str, fields: &[Field]) -> Result<Vec<Value>, Error> {
    let file: toml::Table =
        text.parse().map_err(|e: toml::de::Error| Error(e.to_string().trim_end().into()))?;
    match file.get("schema") {
        Some(toml::Value::Integer(SCHEMA)) => {}
        Some(v) => return Err(Error(format!("schema {v} isn't one this build reads ({SCHEMA})"))),
        None => return Err(Error("no schema".into())),
    }
    let mut values = defaults(fields);
    for (section, body) in &file {
        if section == "schema" {
            continue;
        }
        if !fields.iter().any(|f| f.section == section) {
            return Err(Error(format!("[{section}] isn't a section of this panel")));
        }
        let toml::Value::Table(body) = body else {
            return Err(Error(format!("{section} should be a section, [{section}]")));
        };
        for (key, v) in body {
            let i = fields
                .iter()
                .position(|f| f.section == section && f.key == key)
                .ok_or_else(|| Error(format!("[{section}] has {key}, which isn't on this panel")))?;
            values[i] = read(&fields[i], v).map_err(|e| Error(format!("[{section}] {key} {e}")))?;
        }
    }
    Ok(values)
}

fn read(f: &Field, v: &toml::Value) -> Result<Value, String> {
    match f.kind {
        Kind::Number { lo, hi, .. } => {
            let n = match v {
                toml::Value::Integer(n) => *n as f64,
                toml::Value::Float(n) => *n,
                _ => return Err(format!("= {v} isn't a number")),
            };
            if !(lo..=hi).contains(&n) {
                return Err(format!("= {v} is off its range ({lo} to {hi})"));
            }
            Ok(Value::Number(n))
        }
        Kind::Word { positions, .. } => v
            .as_str()
            .and_then(|s| positions.iter().position(|p| p.eq_ignore_ascii_case(s)))
            .map(Value::Word)
            .ok_or_else(|| {
                let all: Vec<String> = positions.iter().map(|p| format!("{p:?}")).collect();
                format!("= {v} isn't one of {}", all.join(", "))
            }),
        Kind::Toggle { .. } => {
            v.as_bool().map(Value::Toggle).ok_or_else(|| format!("= {v} should be true or false"))
        }
        Kind::Flags { default } => {
            let flags: Option<Vec<bool>> =
                v.as_array().and_then(|a| a.iter().map(toml::Value::as_bool).collect());
            match flags {
                Some(f) if f.len() == default.len() => Ok(Value::Flags(f)),
                _ => Err(format!("= {v} should be {} of true or false, in [ ]", default.len())),
            }
        }
    }
}

/// The values as a file: every field said, a section at a time in the order the list first
/// names them. `values` is one for each of `fields`.
pub fn to_toml(fields: &[Field], values: &[Value]) -> String {
    let mut out = format!("schema = {SCHEMA}\n");
    let mut done: Vec<&str> = vec![];
    for f in fields {
        if done.contains(&f.section) {
            continue;
        }
        done.push(f.section);
        out += &format!("\n[{}]\n", f.section);
        for (f, v) in fields.iter().zip(values).filter(|(o, _)| o.section == f.section) {
            let shown = match (v, f.kind) {
                (Value::Number(n), _) => n.to_string(),
                (Value::Word(i), Kind::Word { positions, .. }) => {
                    toml::Value::String(positions[(*i).min(positions.len() - 1)].into()).to_string()
                }
                (Value::Toggle(b), _) => b.to_string(),
                (Value::Flags(f), _) => format!("{f:?}"),
                // A value of another kind than its field: leave it to its default.
                _ => continue,
            };
            out += &format!("{} = {shown}\n", f.key);
        }
    }
    out
}

/// The ID of these values as a panel of this `kind`.
pub fn id(kind: &str, fields: &[Field], values: &[Value]) -> String {
    let mut lines: Vec<String> = vec![format!("kind={kind}"), format!("schema={SCHEMA}")];
    for (f, v) in fields.iter().zip(values) {
        let said = match (v, f.kind) {
            (Value::Number(n), Kind::Number { lo, step, .. }) => {
                (((n - lo) / step).round() as i64).to_string()
            }
            (Value::Word(i), _) => i.to_string(),
            (Value::Toggle(b), _) => b.to_string(),
            (Value::Flags(f), _) => f.iter().map(|b| if *b { '1' } else { '0' }).collect(),
            (Value::Number(n), _) => n.to_string(),
        };
        lines.push(format!("{}.{}={said}", f.section, f.key));
    }
    lines.sort();
    let canonical: String = lines.iter().map(|l| format!("{l}\n")).collect();
    Sha256::digest(canonical.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIELDS: [Field; 4] = [
        Field {
            section: "osc",
            key: "range",
            kind: Kind::Word { positions: &["LO", "16", "8"], default: 2 },
        },
        Field {
            section: "filter",
            key: "cutoff",
            kind: Kind::Number { lo: 0.0, hi: 10.0, step: 0.1, default: 5.0 },
        },
        Field { section: "filter", key: "keyboard", kind: Kind::Flags { default: &[false, false] } },
        Field {
            section: "osc",
            key: "freq",
            kind: Kind::Number { lo: -7.0, hi: 7.0, step: 0.01, default: 0.0 },
        },
    ];

    fn said(text: &str) -> String {
        parse(text, &FIELDS).unwrap_err().0
    }

    #[test]
    fn a_panel_reads_back_as_it_was_written() {
        let v =
            vec![Value::Word(1), Value::Number(3.5), Value::Flags(vec![true, false]), Value::Number(-0.25)];
        let text = to_toml(&FIELDS, &v);
        assert_eq!(
            text,
            "schema = 1\n\n[osc]\nrange = \"16\"\nfreq = -0.25\n\n[filter]\ncutoff = 3.5\nkeyboard = [true, false]\n"
        );
        assert_eq!(parse(&text, &FIELDS).unwrap(), v);
    }

    #[test]
    fn a_key_left_out_is_its_default() {
        let v = parse("schema = 1\n[osc]\nrange = \"lo\"\n[filter]\ncutoff = 6\n", &FIELDS).unwrap();
        assert_eq!(
            v,
            [Value::Word(0), Value::Number(6.0), Value::Flags(vec![false, false]), Value::Number(0.0)]
        );
    }

    #[test]
    fn whats_wrong_is_said_with_where() {
        assert_eq!(said("[osc]"), "no schema");
        assert!(said("schema = 2").starts_with("schema 2 isn't"));
        assert_eq!(said("schema = 1\n[lfo]"), "[lfo] isn't a section of this panel");
        assert_eq!(said("schema = 1\n[osc]\ncutoff = 1"), "[osc] has cutoff, which isn't on this panel");
        assert_eq!(
            said("schema = 1\n[filter]\ncutoff = 12"),
            "[filter] cutoff = 12 is off its range (0 to 10)"
        );
        assert_eq!(
            said("schema = 1\n[filter]\ncutoff = nan"),
            "[filter] cutoff = nan is off its range (0 to 10)"
        );
        assert!(said("schema = 1\n[osc]\nrange = \"4\"").contains("isn't one of \"LO\""));
        assert!(said("schema = 1\n[filter]\nkeyboard = [true]").contains("should be 2"));
        assert!(said("schema = ").contains("TOML parse error"));
    }

    #[test]
    fn one_switch_is_true_or_false() {
        let f = [Field { section: "a", key: "on", kind: Kind::Toggle { default: false } }];
        let v = parse("schema = 1\n[a]\non = true", &f).unwrap();
        assert_eq!(v, [Value::Toggle(true)]);
        assert_eq!(to_toml(&f, &v), "schema = 1\n\n[a]\non = true\n");
        assert_eq!(parse("schema = 1\n[a]\non = 1", &f).unwrap_err().0, "[a] on = 1 should be true or false");
    }

    #[test]
    fn the_id_is_the_same_within_a_step_and_not_beyond() {
        let v = |cutoff: f64| {
            vec![Value::Word(1), Value::Number(cutoff), Value::Flags(vec![true, false]), Value::Number(0.0)]
        };
        assert_eq!(id("synth", &FIELDS, &v(3.5)), id("synth", &FIELDS, &v(3.52)));
        assert_ne!(id("synth", &FIELDS, &v(3.5)), id("synth", &FIELDS, &v(3.6)));
        assert_ne!(id("synth", &FIELDS, &v(3.5)), id("other", &FIELDS, &v(3.5)));
    }
}
