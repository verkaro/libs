//! A view: a saved filter, the dropdowns' choices written down, compiled to SQL with its values
//! bound, never glued in (`docs/files.md`, "A view").

use serde::Deserialize;

use crate::schema::{Schema, Type};
use crate::text::{check_name, quote, sql_name};
use crate::value::{Value, scaled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Is,
    Isnt,
    Contains,
    Before,
    After,
    More,
    Less,
    From,
    To,
    Empty,
    Filled,
}

impl How {
    pub const ALL: [How; 11] = [
        How::Is,
        How::Isnt,
        How::Contains,
        How::Before,
        How::After,
        How::More,
        How::Less,
        How::From,
        How::To,
        How::Empty,
        How::Filled,
    ];

    pub fn word(self) -> &'static str {
        match self {
            How::Is => "is",
            How::Isnt => "isnt",
            How::Contains => "contains",
            How::Before => "before",
            How::After => "after",
            How::More => "more",
            How::Less => "less",
            How::From => "from",
            How::To => "to",
            How::Empty => "empty",
            How::Filled => "filled",
        }
    }

    pub fn parse(s: &str) -> Result<How, String> {
        How::ALL.into_iter().find(|h| h.word() == s).ok_or_else(|| {
            format!("no way to filter {s:?}; the ways are {}", How::ALL.map(How::word).join(", "))
        })
    }

    /// Whether it takes a value: `empty` and `filled` don't.
    pub fn takes_value(self) -> bool {
        !matches!(self, How::Empty | How::Filled)
    }

    /// The ways that make sense for a type, as its dropdown offers them.
    pub fn for_type(ty: &Type) -> &'static [How] {
        use How::*;
        match ty {
            Type::Text | Type::Note => &[Is, Isnt, Contains, Empty, Filled],
            Type::Choice(_) | Type::YesNo | Type::Reference { .. } => &[Is, Isnt, Empty, Filled],
            Type::Integer | Type::Decimal { .. } => &[Is, Isnt, More, Less, From, To, Empty, Filled],
            Type::Date => &[Is, Isnt, Before, After, From, To, Empty, Filled],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub field: String,
    pub how: How,
    /// As typed or chosen; empty for `empty` and `filled`.
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sort {
    pub field: String,
    pub down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct View {
    pub table: String,
    /// Words to find across the text fields, as `/` does.
    pub find: Option<String>,
    /// All of them, together.
    pub filters: Vec<Filter>,
    pub sort: Vec<Sort>,
}

/// SQL with its values to bind, in order.
#[derive(Debug, Clone, PartialEq)]
pub struct Sql {
    pub text: String,
    pub params: Vec<Param>,
}

/// A value bound to the SQL, as the engine holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Param {
    Text(String),
    Integer(i64),
}

impl std::fmt::Display for Param {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Param::Text(s) => write!(f, "'{}'", s.replace('\'', "''")),
            Param::Integer(n) => write!(f, "{n}"),
        }
    }
}

/// A value as the engine holds it: a decimal as a whole number of its places, yes as 1.
pub fn param(v: &Value) -> Param {
    match v {
        Value::Integer(n) => Param::Integer(*n),
        Value::Decimal(d) => Param::Integer(scaled(d).expect("held to 64 bits when checked")),
        Value::YesNo(b) => Param::Integer(*b as i64),
        other => Param::Text(other.text()),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    table: String,
    find: Option<String>,
    #[serde(default)]
    filter: Vec<RawFilter>,
    #[serde(default)]
    sort: Vec<RawSort>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFilter {
    field: String,
    how: String,
    #[serde(default)]
    value: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSort {
    field: String,
    #[serde(default)]
    down: bool,
}

impl View {
    pub fn parse(text: &str) -> Result<View, String> {
        let r: Raw = toml::from_str(text).map_err(|e| e.message().to_string())?;
        check_name("table", &r.table)?;
        let mut filters = Vec::new();
        for f in r.filter {
            filters.push(Filter { how: How::parse(&f.how)?, field: f.field, value: f.value });
        }
        let sort = r.sort.into_iter().map(|s| Sort { field: s.field, down: s.down }).collect();
        Ok(View { table: r.table, find: r.find.filter(|f| !f.trim().is_empty()), filters, sort })
    }

    /// What a view is now, to name when saving over it: only to compare for equality.
    pub fn version(&self) -> String {
        crate::table::digest(self.write().as_bytes())
    }

    pub fn write(&self) -> String {
        let mut o = format!("table = {}\n", quote(&self.table));
        if let Some(f) = &self.find {
            o.push_str(&format!("find = {}\n", quote(f)));
        }
        for f in &self.filters {
            o.push_str(&format!(
                "\n[[filter]]\nfield = {}\nhow = {}\n",
                quote(&f.field),
                quote(f.how.word())
            ));
            if f.how.takes_value() {
                o.push_str(&format!("value = {}\n", quote(&f.value)));
            }
        }
        for s in &self.sort {
            o.push_str(&format!("\n[[sort]]\nfield = {}\n", quote(&s.field)));
            if s.down {
                o.push_str("down = true\n");
            }
        }
        o
    }

    /// The SQL that finds this view's ids in order, its values bound; or why it can't, by
    /// field. The sort ends by id, so the same rows always come in the same order.
    pub fn compile(&self, schema: &Schema) -> Result<Sql, String> {
        let mut wh = Vec::new();
        let mut params = Vec::new();
        let mut bind = |p: Param| {
            params.push(p);
            format!("?{}", params.len())
        };
        if let Some(words) = &self.find {
            let cols: Vec<String> = schema
                .fields
                .iter()
                .filter(|f| matches!(f.ty, Type::Text | Type::Note | Type::Choice(_)))
                .map(|f| sql_name(&f.name))
                .collect();
            if cols.is_empty() {
                return Err(format!("{} has no text to find words in", self.table));
            }
            for w in words.split_whitespace() {
                let p = bind(Param::Text(w.to_lowercase()));
                let any: Vec<String> = cols.iter().map(|c| format!("instr(lower({c}), {p}) > 0")).collect();
                wh.push(format!("({})", any.join(" OR ")));
            }
        }
        for f in &self.filters {
            let field =
                schema.field(&f.field).ok_or_else(|| format!("{} has no field {}", self.table, f.field))?;
            if !How::for_type(&field.ty).contains(&f.how) {
                return Err(format!(
                    "{}: {} isn't a way to filter {}; its ways are {}",
                    f.field,
                    f.how.word(),
                    field.ty.said(),
                    How::for_type(&field.ty).iter().map(|h| h.word()).collect::<Vec<_>>().join(", ")
                ));
            }
            let c = sql_name(&f.field);
            if !f.how.takes_value() {
                wh.push(match f.how {
                    How::Empty => format!("{c} IS NULL"),
                    _ => format!("{c} IS NOT NULL"),
                });
                continue;
            }
            let v = Value::parse(&field.ty, &f.value)
                .map_err(|e| format!("{}: {e}", f.field))?
                .ok_or_else(|| format!("{}: {} what? Say a value, or use empty", f.field, f.how.word()))?;
            // Words are matched without regard to case, as a person means them.
            let words = matches!(field.ty, Type::Text | Type::Note);
            let p = if words && f.how == How::Contains {
                bind(Param::Text(v.text().to_lowercase()))
            } else {
                bind(param(&v))
            };
            let nc = if words { " COLLATE NOCASE" } else { "" };
            wh.push(match f.how {
                How::Is => format!("{c} = {p}{nc}"),
                How::Isnt => format!("({c} IS NULL OR {c} <> {p}{nc})"),
                How::Contains => format!("instr(lower({c}), {p}) > 0"),
                How::Before | How::Less => format!("{c} < {p}"),
                How::After | How::More => format!("{c} > {p}"),
                How::From => format!("{c} >= {p}"),
                How::To => format!("{c} <= {p}"),
                How::Empty | How::Filled => unreachable!("taken above"),
            });
        }
        let mut order = Vec::new();
        for s in &self.sort {
            let field = schema
                .field(&s.field)
                .ok_or_else(|| format!("{} has no field {} to sort by", self.table, s.field))?;
            let nc = if matches!(field.ty, Type::Text | Type::Note | Type::Choice(_)) {
                " COLLATE NOCASE"
            } else {
                ""
            };
            order.push(format!("{}{nc}{}", sql_name(&s.field), if s.down { " DESC" } else { "" }));
        }
        order.push("\"id\"".into());
        let mut text = format!("SELECT \"id\" FROM {}", sql_name(&self.table));
        if !wh.is_empty() {
            text.push_str(&format!(" WHERE {}", wh.join(" AND ")));
        }
        text.push_str(&format!(" ORDER BY {}", order.join(", ")));
        Ok(Sql { text, params })
    }
}

impl Sql {
    /// The SQL with its values written in, for a person to read on `:sql`. Never run.
    pub fn shown(&self) -> String {
        let mut t = self.text.clone();
        for (i, p) in self.params.iter().enumerate().rev() {
            t = t.replace(&format!("?{}", i + 1), &p.to_string());
        }
        t
    }
}
