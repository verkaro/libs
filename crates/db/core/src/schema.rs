//! A table's schema: its fields in order, each with its type (`docs/files.md`, "A schema").

use serde::Deserialize;

use crate::text::{check_name, list, quote};

/// The most places a decimal may keep. A decimal is held in the engine as a whole number of its
/// smallest part, in 64 bits, so 12 places still leaves a million million whole units.
pub const MAX_PLACES: u32 = 12;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    /// One line of words.
    Text,
    /// Words with line breaks.
    Note,
    /// A whole number, 64 bits.
    Integer,
    /// An exact decimal with its places.
    Decimal { places: u32 },
    /// A day, `2026-11-28`.
    Date,
    /// Yes or no.
    YesNo,
    /// One of a list kept here.
    Choice(Vec<String>),
    /// A record of another table, by its id. `items` makes these the other table's line items:
    /// shown inside its record, removed and restored with it.
    Reference { table: String, items: bool },
}

impl Type {
    /// The word in the file.
    pub fn word(&self) -> &'static str {
        match self {
            Type::Text => "text",
            Type::Note => "note",
            Type::Integer => "integer",
            Type::Decimal { .. } => "decimal",
            Type::Date => "date",
            Type::YesNo => "yesno",
            Type::Choice(_) => "choice",
            Type::Reference { .. } => "reference",
        }
    }

    /// How it's said to a person: `a decimal of 2 places`.
    pub fn said(&self) -> String {
        match self {
            Type::Text => "text".into(),
            Type::Note => "a note".into(),
            Type::Integer => "a whole number".into(),
            Type::Decimal { places } => format!("a decimal of {places} places"),
            Type::Date => "a date".into(),
            Type::YesNo => "yes or no".into(),
            Type::Choice(c) => format!("one of {}", c.join(", ")),
            Type::Reference { table, .. } => format!("a record of {table}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    /// May not be empty.
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schema {
    /// The field that names a record, in a list, a dropdown and a commit's message.
    pub title: Option<String>,
    pub fields: Vec<Field>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSchema {
    title: Option<String>,
    #[serde(default)]
    field: Vec<RawField>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawField {
    name: String,
    #[serde(rename = "type")]
    ty: String,
    #[serde(default)]
    required: bool,
    places: Option<u32>,
    choices: Option<Vec<String>>,
    table: Option<String>,
    #[serde(default)]
    items: bool,
}

impl Schema {
    /// A schema read from its file's text. References to other tables are checked by the
    /// database, which knows them.
    pub fn parse(text: &str) -> Result<Schema, String> {
        let raw: RawSchema = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let mut fields = Vec::new();
        for f in raw.field {
            let n = &f.name;
            check_name("field", n)?;
            if n == "id" {
                return Err("a field can't be called id: every table has its own".into());
            }
            let extra = |what: &str, given: bool| {
                if given {
                    Err(format!("field {n}: {what} is only for a {}", what_for(what)))
                } else {
                    Ok(())
                }
            };
            let ty = match f.ty.as_str() {
                "decimal" => {
                    let places = f.places.ok_or_else(|| format!("field {n}: a decimal needs places"))?;
                    if places > MAX_PLACES {
                        return Err(format!("field {n}: {MAX_PLACES} places at most"));
                    }
                    Type::Decimal { places }
                }
                "choice" => {
                    let c = f.choices.clone().ok_or_else(|| format!("field {n}: a choice needs choices"))?;
                    check_choices(n, &c)?;
                    Type::Choice(c)
                }
                "reference" => {
                    let t = f.table.clone().ok_or_else(|| format!("field {n}: a reference needs a table"))?;
                    check_name("table", &t)?;
                    Type::Reference { table: t, items: f.items }
                }
                "text" => Type::Text,
                "note" => Type::Note,
                "integer" => Type::Integer,
                "date" => Type::Date,
                "yesno" => Type::YesNo,
                other => {
                    return Err(format!(
                        "field {n}: no type {other:?}; the types are text, note, integer, decimal, date, yesno, choice and reference"
                    ));
                }
            };
            if !matches!(ty, Type::Decimal { .. }) {
                extra("places", f.places.is_some())?;
            }
            if !matches!(ty, Type::Choice(_)) {
                extra("choices", f.choices.is_some())?;
            }
            if !matches!(ty, Type::Reference { .. }) {
                extra("table", f.table.is_some())?;
                extra("items", f.items)?;
            }
            if fields.iter().any(|x: &Field| &x.name == n) {
                return Err(format!("field {n} is there twice"));
            }
            fields.push(Field { name: f.name, ty, required: f.required });
        }
        let s = Schema { title: raw.title, fields };
        if let Some(t) = &s.title {
            match s.field(t) {
                None => return Err(format!("the title is {t}, and there's no field {t}")),
                Some(f) if !matches!(f.ty, Type::Text | Type::Choice(_) | Type::Date | Type::Integer) => {
                    return Err(format!(
                        "the title {t} is {}; a title is text, a choice, a date or a number",
                        f.ty.said()
                    ));
                }
                _ => {}
            }
        }
        Ok(s)
    }

    /// The file's text, one way.
    pub fn write(&self) -> String {
        let mut o = String::new();
        if let Some(t) = &self.title {
            o.push_str(&format!("title = {}\n", quote(t)));
        }
        for f in &self.fields {
            if !o.is_empty() {
                o.push('\n');
            }
            o.push_str("[[field]]\n");
            o.push_str(&format!("name = {}\n", quote(&f.name)));
            o.push_str(&format!("type = {}\n", quote(f.ty.word())));
            if f.required {
                o.push_str("required = true\n");
            }
            match &f.ty {
                Type::Decimal { places } => o.push_str(&format!("places = {places}\n")),
                Type::Choice(c) => o.push_str(&format!("choices = {}\n", list(c))),
                Type::Reference { table, items } => {
                    o.push_str(&format!("table = {}\n", quote(table)));
                    if *items {
                        o.push_str("items = true\n");
                    }
                }
                _ => {}
            }
        }
        o
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.name == name)
    }

    pub fn index(&self, name: &str) -> Option<usize> {
        self.fields.iter().position(|f| f.name == name)
    }

    /// The field that makes this table another's line items, and that table.
    pub fn items_of(&self) -> Option<(&Field, &str)> {
        self.fields.iter().find_map(|f| match &f.ty {
            Type::Reference { table, items: true } => Some((f, table.as_str())),
            _ => None,
        })
    }
}

fn what_for(what: &str) -> &'static str {
    match what {
        "places" => "decimal",
        "choices" => "choice",
        _ => "reference",
    }
}

fn check_choices(n: &str, c: &[String]) -> Result<(), String> {
    if c.is_empty() {
        return Err(format!("field {n}: a choice needs at least one choice"));
    }
    for (i, x) in c.iter().enumerate() {
        if x.trim() != x || x.is_empty() || x.contains(['\n', '\r']) {
            return Err(format!(
                "field {n}: the choice {x:?} has to be words on one line, no spaces at its ends"
            ));
        }
        if c[..i].iter().any(|y| y.to_lowercase() == x.to_lowercase()) {
            return Err(format!("field {n}: the choice {x:?} is there twice"));
        }
    }
    Ok(())
}
