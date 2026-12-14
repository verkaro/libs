//! The database as a whole, on the sample of made-up people: the same database is the same
//! bytes; a change kept or refused whole; views and SQL through the engine; layouts drawn.

use db_core::db::{Change, Edit, NewItem, Old, Refusal};
use db_core::export::{Format, write};
use db_core::layout::{Layout, draw};
use db_core::view::{Filter, How, Sort, View};
use db_core::{Answer, Database, Engine, Id, template};

fn sample() -> Database {
    template::make("sample-contacts", "contacts", "testhost").unwrap()
}

fn id(s: &str) -> Id {
    Id::parse(s).unwrap()
}

fn e(field: &str, text: &str) -> Edit {
    Edit { field: field.into(), text: text.into() }
}

#[test]
fn the_same_database_is_the_same_bytes() {
    let db = sample();
    let files = db.files();
    let again = Database::load(&files).unwrap();
    assert_eq!(again, db);
    assert_eq!(again.files(), files);
    // Made twice, the same.
    assert_eq!(sample().files(), files);
    // A note with a line break is quoted as CSV quotes it, LF inside.
    let people = &files["tables/people.csv"];
    assert!(people.starts_with("id,name,role,email,city,day_rate,since,agent,notes,paperwork\n"));
    assert!(people.contains("\"Accents: West Country, Dublin.\nNeeds the script a week ahead.\""));
    assert!(people.ends_with('\n') && !people.contains('\r'));
}

#[test]
fn a_hand_edited_file_is_read_and_written_back_one_way() {
    let mut files = sample().files();
    // Columns out of order, CRLF, quotes where none are needed, a decimal short of its places.
    files.insert(
        "tables/phones.csv".into(),
        "id,number,kind,person\r\n\"4ka8xq2n\",07700 900123,Mobile,2b7kq4mx\r\n".into(),
    );
    let db = Database::load(&files).unwrap();
    assert_eq!(
        db.files()["tables/phones.csv"],
        "id,person,kind,number\n4ka8xq2n,2b7kq4mx,mobile,07700 900123\n"
    );
}

#[test]
fn a_file_that_doesnt_fit_says_where() {
    let mut files = sample().files();
    let p = files["tables/people.csv"].replace("450.00", "four fifty");
    files.insert("tables/people.csv".into(), p);
    let bad = Database::load(&files).unwrap_err();
    assert_eq!(bad.len(), 1);
    let s = bad[0].to_string();
    assert!(s.starts_with("tables/people.csv: line 2: day_rate: "), "{s}");

    let mut files = sample().files();
    let p = files["tables/phones.csv"].replace("2b7kq4mx,mobile", "2b7kq4mz,mobile");
    files.insert("tables/phones.csv".into(), p);
    let s = Database::load(&files).unwrap_err()[0].to_string();
    assert!(s.contains("refers to 2b7kq4mz of people, and there's no such record"), "{s}");
}

#[test]
fn a_change_is_kept_with_its_words() {
    let mut db = sample();
    let k = db
        .apply(&Change::Set {
            table: "people".into(),
            id: id("2b7kq4mx"),
            edits: vec![e("email", "ines@example.net")],
            from: None,
        })
        .unwrap();
    assert_eq!(k.message, "people: Ines Marlow, email changed");
    assert_eq!(k.tables, ["people"]);

    let k = db
        .apply(&Change::Add {
            table: "people".into(),
            edits: vec![e("name", "Pell Arden"), e("role", "Actor"), e("day_rate", "400")],
            items: vec![],
        })
        .unwrap();
    assert_eq!(k.message, "people: Pell Arden added");
    assert_eq!(db.tables["people"].get(&k.id, "role").unwrap().text(), "actor");
    assert_eq!(db.tables["people"].get(&k.id, "day_rate").unwrap().text(), "400.00");

    let k = db
        .apply(&Change::Add {
            table: "phones".into(),
            edits: vec![e("person", &k.id.to_string()), e("number", "07700 900999")],
            items: vec![],
        })
        .unwrap();
    assert_eq!(k.message, "phones: one of Pell Arden's added");
}

#[test]
fn a_refusal_keeps_nothing_and_says_each_field() {
    let mut db = sample();
    let before = db.clone();
    let r = db
        .apply(&Change::Add {
            table: "people".into(),
            edits: vec![e("role", "dancer"), e("since", "2026-02-30"), e("shoe", "9")],
            items: vec![],
        })
        .unwrap_err();
    let Refusal::Problems(p) = &r else { panic!() };
    let fields: Vec<&str> = p.iter().map(|p| p.field.as_deref().unwrap()).collect();
    assert_eq!(fields, ["role", "since", "shoe", "name"]);
    assert_eq!(db, before);

    // A reference to nothing.
    let r = db
        .apply(&Change::Add {
            table: "phones".into(),
            edits: vec![e("person", "zzzzzzzz"), e("number", "1")],
            items: vec![],
        })
        .unwrap_err();
    assert!(r.to_string().contains("no such record"), "{r}");
    // A required field emptied.
    let r = db
        .apply(&Change::Set {
            table: "people".into(),
            id: id("2b7kq4mx"),
            edits: vec![e("name", "  ")],
            from: None,
        })
        .unwrap_err();
    assert_eq!(r.to_string(), "name: may not be empty");
    // Nothing changed is no change.
    let r = db
        .apply(&Change::Set {
            table: "people".into(),
            id: id("2b7kq4mx"),
            edits: vec![e("city", "London")],
            from: None,
        })
        .unwrap_err();
    assert!(r.to_string().starts_with("nothing changed"));
    assert_eq!(db, before);
}

#[test]
fn a_keep_from_an_older_version_is_refused() {
    let mut db = sample();
    let ines = id("2b7kq4mx");
    let began = db.tables["people"].version(&ines).unwrap();
    db.apply(&Change::Set {
        table: "people".into(),
        id: ines,
        edits: vec![e("city", "Hove")],
        from: Some(began.clone()),
    })
    .unwrap();
    let now = db.tables["people"].version(&ines).unwrap();
    assert_ne!(now, began);
    let r = db
        .apply(&Change::Set {
            table: "people".into(),
            id: ines,
            edits: vec![e("city", "Brighton")],
            from: Some(began),
        })
        .unwrap_err();
    assert_eq!(r, Refusal::Changed { now: now.clone() });
    assert_eq!(db.tables["people"].get(&ines, "city").unwrap().text(), "Hove");
}

#[test]
fn a_record_goes_with_its_line_items_and_comes_back() {
    let mut db = sample();
    let ines = id("2b7kq4mx");
    let k = db.apply(&Change::Remove { table: "people".into(), id: ines }).unwrap();
    assert_eq!(k.message, "people: Ines Marlow removed, with 2 phones");
    assert_eq!(k.tables, ["people", "phones"]);
    assert!(db.items_of("phones", &ines).is_empty());

    let back = Change::Restore {
        records: vec![
            Old {
                table: "people".into(),
                id: ines,
                fields: vec![("name".into(), "Ines Marlow".into()), ("shoe".into(), "9".into())],
            },
            Old {
                table: "phones".into(),
                id: id("4ka8xq2n"),
                fields: vec![("person".into(), ines.to_string()), ("number".into(), "07700 900123".into())],
            },
        ],
    };
    let k = db.apply(&back).unwrap();
    assert_eq!(k.message, "people: Ines Marlow restored, with 1 phone");
    assert_eq!(k.notes.len(), 1, "{:?}", k.notes);
    assert_eq!(db.items_of("phones", &ines), [id("4ka8xq2n")]);
    // Never over a record that's there.
    assert!(db.apply(&back).unwrap_err().to_string().contains("never goes over it"));
}

#[test]
fn a_view_compiles_to_sql_with_its_values_bound() {
    let db = sample();
    let v = View {
        table: "people".into(),
        find: None,
        filters: vec![
            Filter { field: "city".into(), how: How::Is, value: "london".into() },
            Filter { field: "role".into(), how: How::Isnt, value: "crew".into() },
            Filter { field: "day_rate".into(), how: How::From, value: "400".into() },
        ],
        sort: vec![Sort { field: "name".into(), down: false }],
    };
    let sql = v.compile(&db.tables["people"].schema).unwrap();
    assert_eq!(
        sql.text,
        "SELECT \"id\" FROM \"people\" WHERE \"city\" = ?1 COLLATE NOCASE AND (\"role\" IS NULL OR \"role\" <> ?2) AND \"day_rate\" >= ?3 ORDER BY \"name\" COLLATE NOCASE, \"id\""
    );
    assert_eq!(sql.shown().matches("40000").count(), 1);
    let eng = Engine::load(&db).unwrap();
    assert_eq!(eng.ids(&sql).unwrap(), [id("2b7kq4mx")]);

    // A value that would be SQL is only ever a value.
    let v = View {
        table: "people".into(),
        find: None,
        filters: vec![Filter {
            field: "name".into(),
            how: How::Contains,
            value: "x'); DROP TABLE people; --".into(),
        }],
        sort: vec![],
    };
    assert!(eng.ids(&v.compile(&db.tables["people"].schema).unwrap()).unwrap().is_empty());
    assert_eq!(eng.read(&db, "SELECT count(*) AS n FROM people").unwrap().rows, [["5"]]);

    // Words found across the text fields, any case.
    let v =
        View { table: "people".into(), find: Some("DUBLIN script".into()), filters: vec![], sort: vec![] };
    assert_eq!(eng.ids(&v.compile(&db.tables["people"].schema).unwrap()).unwrap(), [id("3hw9fz2c")]);

    // A way that doesn't suit the type says so.
    let v = View {
        table: "people".into(),
        find: None,
        filters: vec![Filter { field: "since".into(), how: How::Contains, value: "2024".into() }],
        sort: vec![],
    };
    assert!(v.compile(&db.tables["people"].schema).unwrap_err().contains("isn't a way to filter a date"));
}

#[test]
fn a_view_file_round_trips() {
    let text = "table = \"people\"\nfind = \"low voice\"\n\n[[filter]]\nfield = \"city\"\nhow = \"is\"\nvalue = \"London\"\n\n[[filter]]\nfield = \"email\"\nhow = \"empty\"\n\n[[sort]]\nfield = \"day_rate\"\ndown = true\n";
    assert_eq!(View::parse(text).unwrap().write(), text);
}

#[test]
fn sql_reads_and_never_writes() {
    let db = sample();
    let eng = Engine::load(&db).unwrap();
    let a = eng
        .read(
            &db,
            "SELECT name, day_rate, agent FROM people WHERE day_rate IS NOT NULL ORDER BY day_rate DESC",
        )
        .unwrap();
    assert_eq!(a.rows[0], ["Ines Marlow", "450.00", "yes"]);
    assert_eq!(a.rows.len(), 3);
    let scratch = std::env::temp_dir().join(format!("db-attach-{}", std::process::id()));
    let f = scratch.display();
    for bad in [
        "DELETE FROM people".to_string(),
        "UPDATE people SET name = 'x'".into(),
        "DROP TABLE people".into(),
        "PRAGMA query_only = OFF".into(),
        format!("ATTACH '{f}' AS y"),
        format!("VACUUM INTO '{f}'"),
    ] {
        let e = eng.read(&db, &bad).unwrap_err();
        assert!(e.starts_with("only SQL that reads"), "{bad}: {e}");
    }
    assert!(!scratch.exists(), "a file was made");
    assert_eq!(eng.read(&db, "SELECT count(*) FROM people").unwrap().rows, [["5"]]);
    // A join of a person and their phones.
    let a = eng
        .read(
            &db,
            "SELECT p.name, f.number FROM phones f JOIN people p ON p.id = f.person WHERE f.kind = 'studio'",
        )
        .unwrap();
    assert_eq!(a.rows, [["Quarry Lane Studio", "0113 496 0002"]]);
}

#[test]
fn the_engine_follows_a_kept_change() {
    let mut db = sample();
    let mut eng = Engine::load(&db).unwrap();
    let k = db.apply(&Change::Remove { table: "people".into(), id: id("7cgt3ve6") }).unwrap();
    eng.apply(&db, &k.tables).unwrap();
    assert_eq!(eng.read(&db, "SELECT count(*) FROM phones").unwrap().rows, [["3"]]);
}

#[test]
fn exports_keep_decimals_exact() {
    let db = sample();
    let t = &db.tables["people"];
    let a = Answer::of(t, [id("2b7kq4mx")]);
    let j = write(&a, Format::Json);
    assert!(j.contains("\"day_rate\": 450.00") && j.contains("\"agent\": true"), "{j}");
    let m = write(&a, Format::Markdown);
    assert!(m.lines().nth(1).unwrap().contains("---:"));
    let c = write(&a, Format::Csv);
    assert_eq!(c.lines().count(), 2);
    assert!(write(&a, Format::Vertical).contains("day_rate | 450.00"));
}

#[test]
fn a_default_layout_is_whole_and_round_trips() {
    let db = sample();
    let l = db.layout("people").unwrap();
    assert!(
        l.check(
            &db.tables["people"].schema,
            |t| (t == "phones").then(|| db.tables["phones"].schema.clone()),
            "people"
        )
        .is_empty()
    );
    let text = l.write();
    assert_eq!(Layout::parse(&text).unwrap(), l);
    assert_eq!(Layout::parse(&text).unwrap().write(), text);
    assert!(text.contains("items = { table = \"phones\""), "{text}");
}

#[test]
fn a_record_is_drawn_at_three_sizes() {
    let db = sample();
    let l = db.layout("people").unwrap();
    let who = id("3hw9fz2c");
    let value = |f: &str| db.shown("people", &who, f);
    let items = |t: &str, cols: &[db_core::layout::Column]| {
        db.items_of(t, &who).iter().map(|i| cols.iter().map(|c| db.shown(t, i, &c.field)).collect()).collect()
    };
    for w in [40, 80, 132] {
        let s = draw(&l, w, &value, &items);
        assert!(s.lines().all(|x| x.chars().count() <= w), "wider than {w}:\n{s}");
        assert!(s.contains("TOMAS VEY"), "{s}");
        assert!(s.contains("Needs the script a week ahead."), "{s}");
        assert!(s.contains("07700 900456"), "{s}");
        assert!(s.is_ascii());
    }
    // Narrow, the cells stack: the email and the city on lines of their own.
    let narrow = draw(&l, 40, &value, &items);
    let wide = draw(&l, 80, &value, &items);
    assert!(narrow.lines().count() > wide.lines().count());
    assert!(wide.lines().any(|x| x.contains("actor") && x.contains("tomas@example.org")), "{wide}");
    assert!(!narrow.lines().any(|x| x.contains("actor") && x.contains("tomas@example.org")), "{narrow}");
}

#[test]
fn a_layout_that_doesnt_fit_says_why() {
    let db = sample();
    let bad = "[list]\ncolumns = [{ field = \"nom\", width = 10 }]\n\n[[section]]\nrows = [\n  [{ field = \"name\", span = 8 }, { field = \"city\", span = 6 }],\n  [{ field = \"name\", span = 4, lines = 2 }],\n]\n";
    let l = Layout::parse(bad).unwrap();
    let w = l.check(&db.tables["people"].schema, |_| None, "people");
    assert!(w.iter().any(|x| x.contains("no field nom")), "{w:?}");
    assert!(w.iter().any(|x| x.contains("come to 14")), "{w:?}");
    assert!(w.iter().any(|x| x.contains("in the record twice")), "{w:?}");
    assert!(w.iter().any(|x| x.contains("lines are for a note")), "{w:?}");
}

fn item(table: &str, edits: Vec<Edit>) -> NewItem {
    NewItem { table: table.into(), edits }
}

#[test]
fn a_record_is_added_with_its_line_items_in_one_change() {
    let mut db = sample();
    let phones = db.tables["phones"].rows.len();
    let k = db
        .apply(&Change::Add {
            table: "people".into(),
            edits: vec![e("name", "Pell Arden"), e("role", "actor")],
            items: vec![
                item("phones", vec![e("number", "07700 900111"), e("kind", "mobile")]),
                item("phones", vec![e("number", "0117 496 0000"), e("kind", "home")]),
            ],
        })
        .unwrap();
    assert_eq!(k.message, "people: Pell Arden added, with 2 phones");
    assert_eq!(k.tables, ["people", "phones"]);
    let mine = db.items_of("phones", &k.id);
    assert_eq!(mine.len(), 2);
    assert_eq!(db.tables["phones"].rows.len(), phones + 2);
    let numbers: Vec<String> =
        mine.iter().map(|i| db.tables["phones"].get(i, "number").unwrap().text()).collect();
    assert!(numbers.contains(&"07700 900111".to_string()) && numbers.contains(&"0117 496 0000".to_string()));

    // One item: "1 phone".
    let k = db
        .apply(&Change::Add {
            table: "people".into(),
            edits: vec![e("name", "Bo Ree")],
            items: vec![item("phones", vec![e("number", "1")])],
        })
        .unwrap();
    assert_eq!(k.message, "people: Bo Ree added, with 1 phone");
}

#[test]
fn a_record_with_a_wrong_line_item_is_refused_whole() {
    let mut db = sample();
    let before = db.clone();
    let r = db
        .apply(&Change::Add {
            table: "people".into(),
            edits: vec![e("role", "dancer")],
            items: vec![
                item("phones", vec![e("number", "1")]),
                item("phones", vec![e("kind", "mobile")]),
                item("people", vec![e("name", "X")]),
                item("phones", vec![e("person", "2b7kq4mx"), e("number", "2")]),
            ],
        })
        .unwrap_err();
    let Refusal::Problems(p) = &r else { panic!("{r}") };
    let said: Vec<String> =
        p.iter().map(|p| format!("{}: {}", p.field.as_deref().unwrap_or("-"), p.why)).collect();
    assert_eq!(said.len(), 5, "{said:#?}");
    assert!(said[0].starts_with("role: "), "{said:#?}");
    assert_eq!(said[1], "name: may not be empty");
    assert_eq!(said[2], "phones 2, number: may not be empty");
    assert_eq!(said[3], "people 1: not line items of people; its line items are phones");
    assert_eq!(said[4], "phones 3, person: filled by debi with the new record");
    assert_eq!(db, before);

    // A table with no line items.
    let r = db
        .apply(&Change::Add {
            table: "phones".into(),
            edits: vec![e("person", "2b7kq4mx"), e("number", "3")],
            items: vec![item("phones", vec![e("number", "4")])],
        })
        .unwrap_err();
    assert_eq!(r.to_string(), "phones 1: phones has no line items");
    assert_eq!(db, before);
}

#[test]
fn a_line_item_that_refers_nowhere_is_named_with_the_rest() {
    let mut files = sample().files();
    let table = |to: &str, items: bool| {
        format!(
            "[[field]]\nname = \"{to}\"\ntype = \"reference\"\ntable = \"{to}s\"\n{}",
            if items { "items = true\n" } else { "" }
        )
    };
    let name = "[[field]]\nname = \"name\"\ntype = \"text\"\nrequired = true\n";
    files.insert("tables/products.toml".into(), name.into());
    files.insert("tables/products.csv".into(), "id,name\n".into());
    files.insert("tables/sales.toml".into(), format!("{name}\n{}", table("product", false)));
    files.insert("tables/sales.csv".into(), "id,name,product\n".into());
    files.insert("tables/lines.toml".into(), format!("{}\n{}", table("sale", true), table("product", false)));
    files.insert("tables/lines.csv".into(), "id,sale,product\n".into());
    let mut db = Database::load(&files).unwrap();
    let before = db.clone();

    let bad = || e("product", "33333333");
    let r = db
        .apply(&Change::Add {
            table: "sales".into(),
            edits: vec![bad()],
            items: vec![item("lines", vec![]), item("lines", vec![]), item("lines", vec![bad()])],
        })
        .unwrap_err();
    // The record's own, its missing name, and the third line's: together, with no id never kept.
    let nowhere = "refers to 33333333 of products, and there's no such record";
    assert_eq!(
        r.to_string(),
        format!("name: may not be empty\nproduct: {nowhere}\nlines 3, product: {nowhere}")
    );
    assert_eq!(db, before);
}
