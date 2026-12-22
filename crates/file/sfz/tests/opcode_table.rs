//! `src/opcodes/table.rs`, made from `data/syntax.yml` and `data/overlay.txt`, and checked to be what
//! they make (2026-12-21). `BLESS=1 cargo test -p file-sfz --test opcode_table` writes it.
//!
//! Whatever isn't expected in either stops it, with its name: a key upstream has added, a default
//! that's a sentence, a correction that's no longer one. So a newer `syntax.yml` is looked at, never
//! let in quietly.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use yaml_rust2::yaml::Hash;
use yaml_rust2::{Yaml, YamlLoader};

#[derive(Clone, Debug, PartialEq)]
enum Preset {
    Number(f64),
    Word(String),
    Each(Vec<f64>),
    Depends(String),
}

#[derive(Clone, Debug, PartialEq)]
enum Bound {
    Number(f64),
    HalfRate,
    /// As upstream wrote it, which an overlay line has to put right.
    Words(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Value {
    kind: Option<&'static str>,
    min: Option<Bound>,
    max: Option<Bound>,
    default: Option<Preset>,
    unit: Option<String>,
    /// Each with its dialect, if it has one.
    options: Vec<(String, Option<&'static str>)>,
    also: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Row {
    of: Option<String>,
    /// Whose value it has, if it isn't given one: `of`, till the overlay says it's its own.
    like: Option<String>,
    dialect: &'static str,
    deprecated: bool,
    index: Option<(i64, i64)>,
    value: Value,
}

type Rows = BTreeMap<String, Row>;

fn dialect(s: &str) -> &'static str {
    match s {
        "SFZ v1" => "SfzV1",
        "SFZ v2" => "SfzV2",
        "ARIA" => "Aria",
        "LinuxSampler" => "LinuxSampler",
        "Calfbox" => "Calfbox",
        "sfizz" => "Sfizz",
        _ => panic!("a dialect that isn't known: {s:?}"),
    }
}

fn kind(s: &str) -> Option<&'static str> {
    match s {
        "integer" => Some("Integer"),
        "float" => Some("Float"),
        "string" => Some("Text"),
        "key" => Some("Key"),
        // Upstream's for "nobody's said".
        "" => None,
        _ => panic!("a type that isn't known: {s:?}"),
    }
}

/// A map, seen to hold no key but these.
fn map<'a>(y: &'a Yaml, at: &str, known: &[&str]) -> &'a Hash {
    let map = y.as_hash().unwrap_or_else(|| panic!("{at}: not a map"));
    for key in map.keys() {
        let key = key.as_str().unwrap_or_else(|| panic!("{at}: a key that isn't text"));
        assert!(known.contains(&key), "{at}: a key that isn't known: {key}");
    }
    map
}

fn text<'a>(y: &'a Yaml, at: &str) -> &'a str {
    y.as_str().unwrap_or_else(|| panic!("{at}: not text: {y:?}"))
}

/// What's under a key, if it's there.
fn some<'a>(y: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    Some(&y[key]).filter(|y| !y.is_badvalue())
}

fn list<'a>(y: &'a Yaml, key: &str, at: &str) -> &'a [Yaml] {
    some(y, key).map_or(&[], |l| l.as_vec().unwrap_or_else(|| panic!("{at}: {key} isn't a list")))
}

fn flag(y: &Yaml, key: &str, at: &str) -> bool {
    some(y, key).is_some_and(|b| b.as_bool().unwrap_or_else(|| panic!("{at}: {key} isn't true or false")))
}

fn number(y: &Yaml) -> Option<f64> {
    y.as_i64().map(|n| n as f64).or_else(|| y.as_f64())
}

fn bound(y: &Yaml, key: &str, at: &str) -> Option<Bound> {
    some(y, key).map(|b| match number(b) {
        Some(n) => Bound::Number(n),
        None => Bound::Words(text(b, at).into()),
    })
}

fn value(y: &Yaml, at: &str) -> Value {
    map(y, at, &["type_name", "default", "min", "max", "unit", "options"]);
    let options = list(y, "options", at).iter().map(|o| {
        map(o, at, &["name", "version", "description"]);
        (text(&o["name"], at).into(), some(o, "version").map(|v| dialect(text(v, at))))
    });
    Value {
        kind: some(y, "type_name").and_then(|t| kind(text(t, at))),
        min: bound(y, "min", at),
        max: bound(y, "max", at),
        default: some(y, "default").map(|d| match number(d) {
            Some(n) => Preset::Number(n),
            None => Preset::Word(text(d, at).into()),
        }),
        unit: some(y, "unit").map(|u| text(u, at).into()),
        options: options.collect(),
        also: Vec::new(),
    }
}

fn add(rows: &mut Rows, name: &str, row: Row) {
    // A capital is a number's place and nothing else, none beside another or a digit, and at most
    // three to a name: what `find` counts on.
    let b = name.as_bytes();
    let mut places = 0;
    for (i, c) in b.iter().enumerate() {
        let before = i.checked_sub(1).map(|i| b[i]);
        match c {
            b'N' | b'X' | b'Y' if before != Some(*c) => {
                places += 1;
                assert!(
                    !before.is_some_and(|b| b.is_ascii_alphanumeric() && !b.is_ascii_lowercase()),
                    "{name}"
                );
            }
            b'N' | b'X' | b'Y' | b'a'..=b'z' | b'_' => {}
            b'0'..=b'9' => assert!(!before.is_some_and(|b| b.is_ascii_uppercase()), "{name}"),
            b'*' if i > 0 && i + 1 == b.len() => {}
            _ => panic!("{name:?} isn't an opcode's name"),
        }
    }
    assert!(places <= 3, "{name}: more numbers than find has room for");
    assert!(rows.insert(name.into(), row).is_none(), "{name} is there twice");
}

/// An opcode, its other names, and what modulates it. `under` is the dialect of what it's listed under.
fn opcode(rows: &mut Rows, y: &Yaml, of: Option<&str>, under: Option<&'static str>) {
    let name = text(&y["name"], "an opcode");
    let known =
        ["name", "version", "short_description", "deprecated", "value", "index", "alias", "modulation"];
    map(y, name, &[&known[..], &["macro", "targets"]].concat());
    // `#define` and `#include` are the text's, not opcodes.
    if flag(y, "macro", name) {
        return;
    }
    let dialect = some(y, "version")
        .map(|v| dialect(text(v, name)))
        .or(under)
        .unwrap_or_else(|| panic!("{name} has no version, and is under nothing"));
    let row = Row {
        of: of.map(Into::into),
        like: of.filter(|_| some(y, "value").is_none()).map(Into::into),
        dialect,
        deprecated: flag(y, "deprecated", name),
        index: some(y, "index").map(|i| {
            map(i, name, &["type_name", "min", "max"]);
            (i["min"].as_i64().expect(name), i["max"].as_i64().expect(name))
        }),
        value: some(y, "value").map(|v| value(v, name)).unwrap_or_default(),
    };
    match list(y, "targets", name) {
        [] => add(rows, name, row),
        // `*_mod` and `varNN_*` are one opcode for each thing they reach.
        targets => {
            for target in targets {
                map(target, name, &["name"]);
                let target = text(&target["name"], name);
                // The N of `eqNbw` isn't varNN's.
                let target = if name.contains('N') { target.replace('N', "X") } else { target.into() };
                add(rows, &name.replace('*', &target), row.clone());
            }
        }
    }
    for alias in list(y, "alias", name) {
        opcode(rows, alias, Some(name), Some(dialect));
    }
    if let Some(m) = some(y, "modulation") {
        // `envelope` and `lfo` only say that egN_ and lfoN_ reach it, which have rows of their own.
        map(m, name, &["midi_cc", "velocity", "envelope", "lfo"]);
        for by in ["midi_cc", "velocity"] {
            for y in list(m, by, name) {
                opcode(rows, y, None, Some(dialect));
            }
        }
    }
}

fn category(rows: &mut Rows, y: &Yaml) {
    let name = text(&y["name"], "a category");
    map(y, name, &["name", "id", "url", "short_description", "opcodes", "types"]);
    for y in list(y, "opcodes", name) {
        opcode(rows, y, None, None);
    }
    for y in list(y, "types", name) {
        category(rows, y);
    }
}

/// One change of an overlay line's, on one row.
fn change(rows: &mut Rows, name: &str, change: &str) {
    let (what, to) = change.split_once('=').unwrap_or((change, ""));
    let n = || to.parse::<f64>().unwrap_or_else(|_| panic!("{name}: {change}: not a number"));
    if what == "alias" {
        let main = rows.get(to).unwrap_or_else(|| panic!("{name}: there's no {to}"));
        let row = Row { of: Some(to.into()), like: Some(to.into()), ..main.clone() };
        return add(rows, name, row);
    }
    let row = rows.get_mut(name).unwrap_or_else(|| panic!("the overlay's {name} isn't in syntax.yml"));
    let before = row.clone();
    match what {
        "own" => row.of = None,
        "deprecated" => row.deprecated = true,
        _ => {
            assert!(row.like.is_none(), "{name}: {change}: its value is {:?}'s, so change that", row.like);
            let v = &mut row.value;
            match what {
                "type" => v.kind = kind(to),
                "min" => v.min = Some(Bound::Number(n())),
                "max" if to == "half_rate" => v.max = Some(Bound::HalfRate),
                "max" => v.max = Some(Bound::Number(n())),
                "also" => v.also.push(to.into()),
                "default" => {
                    v.default = match to.split_once(' ') {
                        Some(("depends", words)) => Some(Preset::Depends(words.into())),
                        Some(("each", all)) => {
                            Some(Preset::Each(all.split(' ').map(|n| n.parse().expect(change)).collect()))
                        }
                        None if to == "none" => None,
                        None => Some(to.parse().map_or_else(|_| Preset::Word(to.into()), Preset::Number)),
                        _ => panic!("{name}: {change}: not understood"),
                    }
                }
                _ => panic!("{name}: {change}: not understood"),
            }
        }
    }
    assert!(*row != before, "{name}: {change}: syntax.yml says so already, so the line can go");
}

fn overlay(rows: &mut Rows, text: &str) {
    for line in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let parts =
            line.split_once(" -- ").and_then(|(l, r)| Some((l.split_once(": ")?, r.split_once(": ")?)));
        let Some(((names, changes), (place, _why))) = parts else {
            panic!("not NAME...: CHANGE -- WHERE: WHY: {line}")
        };
        assert!(place.contains(".md") || place.contains("sfizz "), "nowhere to look it up: {line}");
        for name in names.split(' ') {
            for c in changes.split("; ") {
                change(rows, name, c);
            }
        }
    }
}

/// Gives each row with no value of its own the value of the one it's like, now that's settled.
fn follow(rows: &mut Rows) {
    let of: Vec<_> = rows.iter().filter_map(|(n, r)| Some((n.clone(), r.like.clone()?))).collect();
    for (name, main) in of {
        let main = rows[&main].clone();
        assert!(main.like.is_none() && main.of.is_none(), "{name}: another word for another word");
        let row = rows.get_mut(&name).unwrap();
        (row.value, row.index) = (main.value, main.index);
    }
}

fn bound_text(name: &str, b: &Bound) -> String {
    match b {
        Bound::Number(n) => format!("n({n:?})"),
        Bound::HalfRate => "Some(HalfRate)".into(),
        Bound::Words(w) => panic!("{name}: a bound in words needs an overlay line: {w}"),
    }
}

fn write(headers: &[(String, &str, bool)], rows: &Rows) -> String {
    let mut out = String::from(
        "// Made by tests/opcode_table.rs from data/syntax.yml and data/overlay.txt: change those, not this.\n\n\
         use super::Bound::{self, HalfRate};\n\
         use super::Dialect::{Aria, Calfbox, LinuxSampler, Sfizz, SfzV1, SfzV2};\n\
         use super::Type::{Float, Integer, Key, Text};\n\
         use super::{Choice, Header, Opcode, Preset, Value};\n\n\
         const fn n(n: f64) -> Option<Bound> {\n    Some(Bound::Number(n))\n}\n\n\
         const VALUE: Value =\n    \
         Value { kind: None, min: None, max: None, default: None, unit: None, options: &[], also: &[] };\n\
         const OPCODE: Opcode =\n    \
         Opcode { name: \"\", of: None, dialect: SfzV1, deprecated: false, index: None, value: VALUE };\n\n\
         /// In the documentation's order.\npub static HEADERS: &[Header] = &[\n",
    );
    for (name, dialect, deprecated) in headers {
        writeln!(out, "    Header {{ name: {name:?}, dialect: {dialect}, deprecated: {deprecated} }},")
            .unwrap();
    }
    out.push_str("];\n\n/// In order of name, byte by byte.\npub static OPCODES: &[Opcode] = &[\n");
    for (name, r) in rows {
        write!(out, "    Opcode {{ name: {name:?}, dialect: {}", r.dialect).unwrap();
        if let Some(of) = &r.of {
            write!(out, ", of: Some({of:?})").unwrap();
        }
        if r.deprecated {
            out.push_str(", deprecated: true");
        }
        if let Some(index) = r.index {
            write!(out, ", index: Some({index:?})").unwrap();
        }
        let v = &r.value;
        if *v != Value::default() {
            out.push_str(", value: Value { ");
            if let Some(kind) = v.kind {
                write!(out, "kind: Some({kind}), ").unwrap();
            }
            for (which, b) in [("min", &v.min), ("max", &v.max)] {
                if let Some(b) = b {
                    write!(out, "{which}: {}, ", bound_text(name, b)).unwrap();
                }
            }
            if let Some(d) = &v.default {
                let d = match d {
                    Preset::Number(n) => format!("Number({n:?})"),
                    Preset::Word(w) => {
                        let word =
                            w.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
                        assert!(
                            word && v.kind == Some("Text"),
                            "{name}: a default that needs an overlay line: {w}"
                        );
                        let listed = v.options.is_empty() || v.options.iter().any(|o| o.0 == *w);
                        assert!(listed, "{name}: {w} isn't one of its options");
                        format!("Word({w:?})")
                    }
                    Preset::Each(all) => format!("Each(&{all:?})"),
                    Preset::Depends(words) => format!("Depends({words:?})"),
                };
                write!(out, "default: Some(Preset::{d}), ").unwrap();
            }
            if let Some(unit) = &v.unit {
                write!(out, "unit: Some({unit:?}), ").unwrap();
            }
            if !v.options.is_empty() {
                let all = v.options.iter().map(|(name, dialect)| {
                    let dialect = dialect.map_or("None".into(), |d| format!("Some({d})"));
                    format!("Choice {{ name: {name:?}, dialect: {dialect} }}")
                });
                write!(out, "options: &[{}], ", all.collect::<Vec<_>>().join(", ")).unwrap();
            }
            if !v.also.is_empty() {
                write!(out, "also: &{:?}, ", v.also).unwrap();
            }
            out.push_str("..VALUE }");
        }
        out.push_str(", ..OPCODE },\n");
    }
    out.push_str("];\n");
    out
}

/// The table's text, from the two files' text.
fn table(syntax: &str, corrections: &str) -> String {
    let docs = YamlLoader::load_from_str(syntax).unwrap();
    let [doc] = &docs[..] else { panic!("syntax.yml is one document") };
    map(doc, "syntax.yml", &["format", "versions", "headers", "categories"]);
    assert_eq!(doc["format"].as_i64(), Some(2), "syntax.yml's format has moved on");
    let headers: Vec<_> = list(doc, "headers", "syntax.yml")
        .iter()
        .map(|h| {
            map(h, "a header", &["name", "short_description", "version", "deprecated"]);
            let name = text(&h["name"], "a header");
            (name.to_string(), dialect(text(&h["version"], name)), flag(h, "deprecated", name))
        })
        .collect();
    let mut rows = Rows::new();
    for y in list(doc, "categories", "syntax.yml") {
        category(&mut rows, y);
    }
    overlay(&mut rows, corrections);
    follow(&mut rows);
    write(&headers, &rows)
}

#[test]
fn the_table_is_what_its_sources_make() {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |p: &str| fs::read_to_string(here.join(p)).unwrap_or_else(|e| panic!("{p}: {e}"));
    let got = table(&read("data/syntax.yml"), &read("data/overlay.txt"));
    let path = "src/opcodes/table.rs";
    if std::env::var_os("BLESS").is_some() {
        return fs::write(here.join(path), got).unwrap();
    }
    let want = read(path);
    if got != want {
        let line = got.lines().zip(want.lines()).position(|(a, b)| a != b);
        let line = line.unwrap_or(got.lines().count().min(want.lines().count()));
        panic!(
            "{path} isn't what data/ makes (BLESS=1 writes it), from line {}:\n  there {:?}\n  made  {:?}",
            line + 1,
            want.lines().nth(line).unwrap_or(""),
            got.lines().nth(line).unwrap_or(""),
        );
    }
}

/// A file of one opcode, `a`, with this under it.
fn one(more: &str) -> String {
    format!(
        "format: 2\nheaders: []\ncategories:\n- name: \"C\"\n  opcodes:\n  - name: \"a\"\n    version: \"ARIA\"\n{more}"
    )
}

/// What stops it, in words.
fn stopped(syntax: &str, corrections: &str) -> String {
    let (syntax, corrections) = (syntax.to_string(), corrections.to_string());
    let e = std::panic::catch_unwind(move || table(&syntax, &corrections)).expect_err("nothing stopped it");
    e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap()
}

#[test]
fn what_is_not_expected_stops_it() {
    let float = "    value:\n      type_name: \"float\"\n      min: 0\n";
    assert!(table(&one(float), "a: min=-1 -- opcodes/a.md: it says so\n").contains("min: n(-1.0)"));
    for (syntax, corrections, want) in [
        (one("    colour: 1\n"), "", "a key that isn't known: colour"),
        (one("  - name: \"a\"\n    version: \"ARIA\"\n"), "", "a is there twice"),
        (one("  - name: \"b\"\n"), "", "b has no version"),
        (one("  - name: \"b\"\n    version: \"SFZ v3\"\n"), "", "a dialect that isn't known"),
        (one("  - name: \"egN9\"\n    version: \"ARIA\"\n"), "", "egN9"),
        (one("    value:\n      type_name: \"note\"\n"), "", "a type that isn't known"),
        (one("    value:\n      default: \"<b>x</b>\"\n"), "", "a default that needs an overlay line"),
        (one("    value:\n      max: \"SampleRate / 2\"\n"), "", "a bound in words"),
        (one(float), "a: min=0 -- opcodes/a.md: it says so\n", "syntax.yml says so already"),
        (one(float), "b: min=0 -- opcodes/a.md: it says so\n", "the overlay's b isn't in syntax.yml"),
        (one(float), "a: min=1\n", "WHERE: WHY"),
        (one(float), "a: min=1 -- a hunch: it felt right\n", "nowhere to look it up"),
        (one(float), "a: least=1 -- opcodes/a.md: it says so\n", "not understood"),
    ] {
        let said = stopped(&syntax, corrections);
        assert!(said.contains(want), "wanted {want:?}, and it said {said:?}");
    }
}
