//! The templates a database is made from: contacts, with phones as its line items; a sample of
//! it with made-up people; and empty (`docs/plan.md`, "Templates"). Inventory comes second.
//!
//! No template has a field for what git mustn't keep (`docs/files.md`, "What never goes in a
//! database"): contacts has `paperwork`, to say where such a paper is.

use crate::config::{Config, Push};
use crate::db::Database;
use crate::id::Id;
use crate::schema::Schema;
use crate::table::Table;
use crate::value::Value;

pub const TEMPLATES: [(&str, &str); 3] = [
    ("contacts", "people, and their phones as line items"),
    ("sample-contacts", "contacts with a few made-up people in it, to try things on"),
    ("empty", "no tables yet"),
];

const PEOPLE: &str = r#"title = "name"

[[field]]
name = "name"
type = "text"
required = true

[[field]]
name = "role"
type = "choice"
choices = ["actor", "crew", "studio", "supplier", "other"]

[[field]]
name = "email"
type = "text"

[[field]]
name = "city"
type = "text"

[[field]]
name = "day_rate"
type = "decimal"
places = 2

[[field]]
name = "since"
type = "date"

[[field]]
name = "agent"
type = "yesno"

[[field]]
name = "notes"
type = "note"

[[field]]
name = "paperwork"
type = "text"
"#;

const PHONES: &str = r#"[[field]]
name = "person"
type = "reference"
required = true
table = "people"
items = true

[[field]]
name = "kind"
type = "choice"
choices = ["mobile", "home", "work", "studio"]

[[field]]
name = "number"
type = "text"
required = true
"#;

/// Made-up people, fixed ids, so the sample is the same bytes every time it's made.
const SAMPLE: [(&str, [&str; 9]); 5] = [
    (
        "2b7kq4mx",
        [
            "Ines Marlow",
            "actor",
            "ines@example.org",
            "London",
            "450.00",
            "2024-03-11",
            "yes",
            "Warm low voice. Best before noon.",
            "Agreement signed, in the office file.",
        ],
    ),
    (
        "3hw9fz2c",
        [
            "Tomas Vey",
            "actor",
            "tomas@example.org",
            "Bristol",
            "380.00",
            "2025-01-20",
            "no",
            "Accents: West Country, Dublin.\nNeeds the script a week ahead.",
            "",
        ],
    ),
    ("5npd8ras", ["Odile Fenn", "crew", "odile@example.org", "London", "300.00", "2023-09-02", "no", "", ""]),
    (
        "7cgt3ve6",
        [
            "Quarry Lane Studio",
            "studio",
            "bookings@example.com",
            "Leeds",
            "",
            "2022-06-15",
            "no",
            "Live room 6 x 4 m. Parking at the back.",
            "",
        ],
    ),
    ("9mzj6ytb", ["Harbour Cable Co", "supplier", "orders@example.com", "", "", "", "no", "", ""]),
];

const SAMPLE_PHONES: [(&str, &str, &str, &str); 5] = [
    ("4ka8xq2n", "2b7kq4mx", "mobile", "07700 900123"),
    ("6dr2pw9h", "2b7kq4mx", "home", "020 7946 0018"),
    ("8fe5ms3v", "3hw9fz2c", "mobile", "07700 900456"),
    ("akh7tc4z", "7cgt3ve6", "studio", "0113 496 0002"),
    ("bq3yn8ue", "7cgt3ve6", "work", "0113 496 0007"),
];

/// What to tell someone who has just made a database from `template`, if anything.
pub fn warning(template: &str) -> Option<&'static str> {
    matches!(template, "contacts" | "sample-contacts").then_some(
        "No home addresses, tax IDs or bank details: git keeps everything, in every clone.\n\
         paperwork says where such a paper is kept.",
    )
}

/// A database from a template, named `name`, its home `home`.
pub fn make(template: &str, name: &str, home: &str) -> Result<Database, String> {
    let config = Config { name: name.into(), home: home.into(), push: Push::Asked, team: Vec::new() };
    let mut db = Database::new(config);
    match template {
        "empty" => {}
        "contacts" | "sample-contacts" => {
            let people = Table::new("people", Schema::parse(PEOPLE).expect("the template's schema"));
            let phones = Table::new("phones", Schema::parse(PHONES).expect("the template's schema"));
            db.tables.insert("people".into(), people);
            db.tables.insert("phones".into(), phones);
            if template == "sample-contacts" {
                fill(&mut db);
            }
        }
        o => {
            return Err(format!(
                "no template {o:?}; there's {}",
                TEMPLATES.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
            ));
        }
    }
    Ok(db)
}

fn fill(db: &mut Database) {
    let row = |t: &Table, vals: &[&str]| -> Vec<Option<Value>> {
        t.schema
            .fields
            .iter()
            .zip(vals)
            .map(|(f, v)| Value::parse(&f.ty, v).expect("the sample fits"))
            .collect()
    };
    let people = db.tables.get_mut("people").unwrap();
    for (id, vals) in SAMPLE {
        let r = row(people, &vals);
        people.rows.insert(Id::parse(id).unwrap(), r);
    }
    let phones = db.tables.get_mut("phones").unwrap();
    for (id, who, kind, number) in SAMPLE_PHONES {
        let r = row(phones, &[who, kind, number]);
        phones.rows.insert(Id::parse(id).unwrap(), r);
    }
}
