//! Files looked at before they're tables: each format, the types guessed, a schema made, rows
//! that don't fit said by their row.

use db_core::Type;
use db_core::import::{Source, analyse, table};

fn types(src: Source, text: &str) -> Vec<(String, Type)> {
    analyse(src, text).unwrap().schema.fields.into_iter().map(|f| (f.name, f.ty)).collect()
}

const CSV: &str = "Name,Phone,Fee,Since,Agent?,Kind\n\
Ada Byron,07700 900001,12.5,2025-01-02,yes,actor\n\
Bo Ree,+44 7700 900002,300,2024-05-06,no,crew\n\
Cy Moss,07700 900003,7.25,2023-07-08,no,actor\n\
Di Lune,07700 900004,0.5,,yes,actor\n\
Ed Fyne,07700 900005,1,2022-02-02,no,crew\n\
Fa Oak,07700 900006,2,2021-03-03,no,actor\n";

#[test]
fn csv_types_guessed() {
    let t = types(Source::Csv, CSV);
    assert_eq!(
        t,
        [
            ("name".into(), Type::Text),
            ("phone".into(), Type::Text),
            ("fee".into(), Type::Decimal { places: 2 }),
            ("since".into(), Type::Date),
            ("agent".into(), Type::YesNo),
            ("kind".into(), Type::Choice(vec!["actor".into(), "crew".into()])),
        ]
    );
    let a = analyse(Source::Csv, CSV).unwrap();
    assert_eq!(a.schema.title.as_deref(), Some("name"));
    let (t, _) = table(&a, "people", a.schema.clone()).unwrap();
    assert_eq!(t.rows.len(), 6);
    assert!(t.write().contains(",12.50,2025-01-02,yes,actor\n"));
}

#[test]
fn tsv_json_jsonl_yaml() {
    assert_eq!(types(Source::Tsv, "a\tb\n1\tx\n2\ty\n")[0].1, Type::Integer);
    let j = r#"[{"name": "Ada", "n": 3, "ok": true, "tags": ["a", "b"]}, {"name": "Bo", "n": null, "extra": "e"}]"#;
    let a = analyse(Source::Json, j).unwrap();
    assert_eq!(a.names, ["name", "n", "ok", "tags", "extra"]);
    assert_eq!(a.rows[0][3], "[\"a\",\"b\"]");
    assert_eq!(a.rows[1][1], "");
    assert!(a.notes.iter().any(|n| n.contains("kept as their JSON")));
    let l = analyse(Source::Jsonl, "{\"x\": 1.5}\n\n{\"x\": 2}\n").unwrap();
    assert_eq!(l.schema.fields[0].ty, Type::Decimal { places: 1 });
    let y =
        analyse(Source::Yaml, "- name: Ada\n  born: 2001-02-03\n- name: Bo\n  born: 2002-03-04\n").unwrap();
    assert_eq!(y.schema.fields[1].ty, Type::Date);
    assert!(analyse(Source::Json, "{\"a\": 1}").unwrap_err().contains("list of objects"));
}

#[test]
fn names_made_fields() {
    let a = analyse(Source::Csv, "ID,First Name,first name,2nd,\nx,a,b,c,d\n").unwrap();
    assert_eq!(a.names, ["old_id", "first_name", "first_name_2", "f_2nd", "field_5"]);
}

#[test]
fn rows_that_dont_fit_a_changed_schema_are_said() {
    let a = analyse(Source::Csv, CSV).unwrap();
    let mut s = a.schema.clone();
    s.fields[2].ty = Type::Integer;
    let bad = table(&a, "people", s).unwrap_err();
    let rows: Vec<usize> = bad.iter().map(|m| m.line.unwrap()).collect();
    assert_eq!(rows, [1, 3, 4]);
}
