//! A file looked at before it's a table, as trdsql's `-a` does: the fields it seems to have,
//! the types they seem to be, a few rows, and a schema to accept or change (`docs/plan.md`,
//! "Importing"). CSV, TSV, JSON, JSONL and YAML.

use std::collections::BTreeMap;

use yaml_rust2::{Yaml, YamlLoader};

use crate::csv;
use crate::id::Id;
use crate::schema::{Field, Schema, Type};
use crate::table::{Misfit, Table};
use crate::value::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Csv,
    Tsv,
    Json,
    Jsonl,
    Yaml,
}

impl Source {
    /// By a file's extension, or a name given.
    pub fn parse(s: &str) -> Result<Source, String> {
        match s.to_lowercase().as_str() {
            "csv" => Ok(Source::Csv),
            "tsv" | "tab" => Ok(Source::Tsv),
            "json" => Ok(Source::Json),
            "jsonl" | "ndjson" => Ok(Source::Jsonl),
            "yaml" | "yml" => Ok(Source::Yaml),
            o => Err(format!("debi reads csv, tsv, json, jsonl and yaml, not {o:?}; say which with --as")),
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Source::Csv => "CSV",
            Source::Tsv => "TSV",
            Source::Json => "JSON",
            Source::Jsonl => "JSONL",
            Source::Yaml => "YAML",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Analysis {
    pub source: Source,
    /// The file's own names for its columns.
    pub headers: Vec<String>,
    /// The field each column would be.
    pub names: Vec<String>,
    /// The schema guessed: accept it, or change it and give it back.
    pub schema: Schema,
    pub rows: Vec<Vec<String>>,
    /// What's worth knowing: a name changed, a value of JSON kept as text.
    pub notes: Vec<String>,
}

/// The file's columns and rows, and what it seems to be.
pub fn analyse(src: Source, text: &str) -> Result<Analysis, String> {
    let mut notes = Vec::new();
    let (headers, rows) = match src {
        Source::Csv => {
            let lines = csv::read(text)?;
            let mut it = lines.into_iter().map(|l| l.fields);
            let head = it.next().ok_or("an empty file: no header")?;
            if head.len() == 1 && head[0].contains('\t') {
                notes.push("one column with tabs in it: it may be TSV, --as tsv".into());
            } else if head.len() == 1 && head[0].contains(';') {
                notes.push(
                    "one column with semicolons in it: debi reads commas only; save it again with commas"
                        .into(),
                );
            }
            (head, it.collect::<Vec<_>>())
        }
        Source::Tsv => {
            let mut it = text
                .lines()
                .map(|l| l.trim_end_matches('\r').split('\t').map(String::from).collect::<Vec<_>>());
            let head = it.next().ok_or("an empty file: no header")?;
            (head, it.filter(|r| !(r.len() == 1 && r[0].is_empty())).collect())
        }
        Source::Json => {
            let v: serde_json::Value = serde_json::from_str(text).map_err(|e| format!("not JSON: {e}"))?;
            let serde_json::Value::Array(items) = v else {
                return Err("JSON that's a table is a list of objects, [ {...}, {...} ]".into());
            };
            objects(items.into_iter().map(Ok), &mut notes)?
        }
        Source::Jsonl => {
            let items = text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()).map(|(n, l)| {
                serde_json::from_str::<serde_json::Value>(l)
                    .map_err(|e| format!("line {}: not JSON: {e}", n + 1))
            });
            objects(items, &mut notes)?
        }
        Source::Yaml => {
            let docs = YamlLoader::load_from_str(text).map_err(|e| format!("not YAML: {e}"))?;
            let Some(Yaml::Array(items)) = docs.into_iter().next() else {
                return Err("YAML that's a table is a list of mappings, each - name: ...".into());
            };
            objects(items.into_iter().map(|y| Ok(yaml_json(y))), &mut notes)?
        }
    };
    let names = field_names(&headers, &mut notes);
    let n = headers.len();
    let mut rows: Vec<Vec<String>> = rows;
    for (i, r) in rows.iter_mut().enumerate() {
        if r.len() > n {
            notes.push(format!(
                "row {}: {} fields and the header has {n}; the rest are left out",
                i + 1,
                r.len()
            ));
        }
        r.resize(n, String::new());
    }
    let mut fields: Vec<Field> = names
        .iter()
        .enumerate()
        .map(|(i, name)| Field {
            name: name.clone(),
            ty: guess(rows.iter().map(|r| r[i].as_str())),
            required: false,
        })
        .collect();
    let title = fields
        .iter()
        .enumerate()
        .find(|(i, f)| f.ty == Type::Text && rows.iter().all(|r| !r[*i].trim().is_empty()))
        .map(|(i, _)| i);
    if let Some(i) = title {
        fields[i].required = true;
    }
    let schema = Schema { title: title.map(|i| fields[i].name.clone()), fields };
    Ok(Analysis { source: src, headers, names, schema, rows, notes })
}

/// Objects as rows: every key seen, in the order first seen. A value that's a list or an
/// object is kept as its JSON, as trdsql keeps it.
fn objects(
    items: impl Iterator<Item = Result<serde_json::Value, String>>,
    notes: &mut Vec<String>,
) -> Result<(Vec<String>, Vec<Vec<String>>), String> {
    let mut heads: Vec<String> = Vec::new();
    let mut maps: Vec<BTreeMap<String, String>> = Vec::new();
    let mut nested = false;
    for (n, it) in items.enumerate() {
        let serde_json::Value::Object(o) = it? else {
            return Err(format!("item {}: not an object; a table's rows are objects", n + 1));
        };
        let mut m = BTreeMap::new();
        for (k, v) in o {
            if !heads.contains(&k) {
                heads.push(k.clone());
            }
            let s = match v {
                serde_json::Value::Null => String::new(),
                serde_json::Value::String(s) => s,
                serde_json::Value::Bool(b) => if b { "yes" } else { "no" }.into(),
                serde_json::Value::Number(x) => x.to_string(),
                other => {
                    nested = true;
                    other.to_string()
                }
            };
            m.insert(k, s);
        }
        maps.push(m);
    }
    if nested {
        notes.push("lists and objects inside a row are kept as their JSON, as text".into());
    }
    let rows = maps
        .into_iter()
        .map(|mut m| heads.iter().map(|h| m.remove(h).unwrap_or_default()).collect())
        .collect();
    Ok((heads, rows))
}

fn yaml_json(y: Yaml) -> serde_json::Value {
    use serde_json::Value as J;
    match y {
        Yaml::Real(s) | Yaml::String(s) => J::String(s),
        Yaml::Integer(n) => J::Number(n.into()),
        Yaml::Boolean(b) => J::Bool(b),
        Yaml::Array(a) => J::Array(a.into_iter().map(yaml_json).collect()),
        Yaml::Hash(h) => J::Object(
            h.into_iter()
                .map(|(k, v)| {
                    let k = match k {
                        Yaml::String(s) | Yaml::Real(s) => s,
                        Yaml::Integer(n) => n.to_string(),
                        Yaml::Boolean(b) => b.to_string(),
                        _ => "key".into(),
                    };
                    (k, yaml_json(v))
                })
                .collect(),
        ),
        _ => J::Null,
    }
}

/// A field's name for each column: lowercase, `_` for the rest, unique; `id` is debi's own.
fn field_names(heads: &[String], notes: &mut Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for (i, h) in heads.iter().enumerate() {
        let mut s: String = h
            .trim()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '_' })
            .collect();
        while s.contains("__") {
            s = s.replace("__", "_");
        }
        let mut s = s.trim_matches('_').to_string();
        if s.is_empty() {
            s = format!("field_{}", i + 1);
        }
        if !s.as_bytes()[0].is_ascii_lowercase() {
            s = format!("f_{s}");
        }
        s.truncate(36);
        if s == "id" {
            s = "old_id".into();
        }
        let base = s.clone();
        let mut k = 2;
        while out.contains(&s) {
            s = format!("{base}_{k}");
            k += 1;
        }
        if s != h.trim().to_lowercase() {
            notes.push(format!("{h:?} is the field {s}"));
        }
        out.push(s);
    }
    out
}

/// A type that every value fits, the narrowest: yes or no, a whole number, a decimal, a date,
/// a choice of a few, a note when there's a line break, and text otherwise.
fn guess<'a>(vals: impl Iterator<Item = &'a str> + Clone) -> Type {
    let filled: Vec<&str> = vals.map(str::trim).filter(|v| !v.is_empty()).collect();
    if filled.is_empty() {
        return Type::Text;
    }
    let all = |f: &dyn Fn(&str) -> bool| filled.iter().all(|v| f(v));
    if filled.iter().any(|v| v.contains('\n')) {
        return Type::Note;
    }
    if all(&|v| matches!(v.to_lowercase().as_str(), "yes" | "no" | "true" | "false")) {
        return Type::YesNo;
    }
    // A leading 0 or + is a phone number or a code: text, so it's kept as written.
    let plain =
        |v: &str| !(v.starts_with('+') || (v.len() > 1 && v.starts_with('0') && !v.starts_with("0.")));
    if all(&|v| plain(v) && v.parse::<i64>().is_ok()) {
        return Type::Integer;
    }
    let places = |v: &str| v.split_once('.').map(|(_, f)| f.len() as u32).unwrap_or(0);
    if all(&|v| {
        plain(v.trim_start_matches('-'))
            && !v.contains(['e', 'E', ','])
            && v.parse::<rust_decimal::Decimal>().is_ok()
            && places(v) <= crate::schema::MAX_PLACES
    }) {
        let p = filled.iter().map(|v| places(v)).max().unwrap_or(0);
        let ty = Type::Decimal { places: p };
        if filled.iter().all(|v| Value::parse(&ty, v).is_ok()) {
            return ty;
        }
    }
    if all(&|v| Value::parse(&Type::Date, v).is_ok()) {
        return Type::Date;
    }
    // A choice is 8 at most: counting stops past that, so a column of names isn't compared
    // with itself, name by name.
    let mut seen: Vec<&str> = Vec::new();
    let mut lower = std::collections::HashSet::new();
    for v in &filled {
        if lower.insert(v.to_lowercase()) {
            seen.push(v);
            if seen.len() > 8 {
                break;
            }
        }
    }
    if seen.len() <= 8
        && filled.len() >= 6
        && filled.len() >= 2 * seen.len()
        && seen.iter().all(|s| s.chars().count() <= 30)
    {
        return Type::Choice(seen.iter().map(|s| s.to_string()).collect());
    }
    Type::Text
}

/// The rows as a table of `schema`: each field from the column of its name, others left
/// empty; columns the schema doesn't name left out. Every row checked, every one that doesn't fit
/// said, by its line in the file's rows (the header is row 0).
pub fn table(a: &Analysis, name: &str, schema: Schema) -> Result<(Table, Vec<String>), Vec<Misfit>> {
    let mut t = Table::new(name, schema);
    let mut notes = Vec::new();
    for (h, n) in a.headers.iter().zip(&a.names) {
        if t.schema.field(n).is_none() {
            notes.push(format!("{h:?} isn't in the schema, so it's left out"));
        }
    }
    let at: Vec<Option<usize>> =
        t.schema.fields.iter().map(|f| a.names.iter().position(|n| n == &f.name)).collect();
    let mut bad = Vec::new();
    for (r, row) in a.rows.iter().enumerate() {
        let mut out = Vec::new();
        for (f, i) in t.schema.fields.iter().zip(&at) {
            let text = i.map(|i| row[i].as_str()).unwrap_or("");
            match Value::parse(&f.ty, text) {
                Ok(None) if f.required => bad.push(Misfit {
                    line: Some(r + 1),
                    field: Some(f.name.clone()),
                    why: "empty, and it may not be".into(),
                }),
                Ok(v) => out.push(v),
                Err(why) => bad.push(Misfit { line: Some(r + 1), field: Some(f.name.clone()), why }),
            }
        }
        if out.len() == t.schema.fields.len() {
            let id = Id::new(|i| t.rows.contains_key(i));
            t.rows.insert(id, out);
        }
    }
    if bad.is_empty() { Ok((t, notes)) } else { Err(bad) }
}
