//! A table: its schema and its rows, read from its CSV and written back one way (`docs/files.md`,
//! "A table").

use std::collections::BTreeMap;

use crate::csv;
use crate::id::Id;
use crate::schema::Schema;
use crate::value::Value;

/// A record's fields, in the schema's order; `None` is empty.
pub type Row = Vec<Option<Value>>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub schema: Schema,
    /// The rows by id, which is the order they're written in.
    pub rows: BTreeMap<Id, Row>,
}

/// Where a file doesn't fit: its line and field when there's one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    pub line: Option<usize>,
    pub field: Option<String>,
    pub why: String,
}

impl Misfit {
    pub fn new(why: impl Into<String>) -> Misfit {
        Misfit { line: None, field: None, why: why.into() }
    }
}

impl std::error::Error for Misfit {}

impl std::fmt::Display for Misfit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if let Some(l) = self.line {
            write!(f, "line {l}: ")?;
        }
        if let Some(x) = &self.field {
            write!(f, "{x}: ")?;
        }
        f.write_str(&self.why)
    }
}

impl Table {
    pub fn new(name: &str, schema: Schema) -> Table {
        Table { name: name.into(), schema, rows: BTreeMap::new() }
    }

    /// A table from its CSV, every value checked against the schema. A header may name the
    /// fields in any order; they're written back in the schema's.
    pub fn read(name: &str, schema: Schema, text: &str) -> Result<Table, Misfit> {
        let lines = csv::read(text).map_err(Misfit::new)?;
        let mut t = Table::new(name, schema);
        let Some((head, body)) = lines.split_first() else {
            return Err(Misfit::new("no header: the first line names the fields, id first"));
        };
        let at =
            |l: usize, f: Option<&str>, why: String| Misfit { line: Some(l), field: f.map(Into::into), why };
        if head.fields.first().map(String::as_str) != Some("id") {
            return Err(at(1, None, "the header's first field has to be id".into()));
        }
        // Where each schema field is in the file.
        let mut place = Vec::new();
        for f in &t.schema.fields {
            match head.fields.iter().position(|h| h == &f.name) {
                Some(i) => place.push(i),
                None => return Err(at(1, Some(&f.name), "in the schema and not in the header".into())),
            }
        }
        for (i, h) in head.fields.iter().enumerate().skip(1) {
            if t.schema.field(h).is_none() {
                return Err(at(1, Some(h), "in the header and not in the schema".into()));
            }
            if head.fields[..i].contains(h) {
                return Err(at(1, Some(h), "in the header twice".into()));
            }
        }
        for line in body {
            if line.fields.len() != head.fields.len() {
                return Err(at(
                    line.at,
                    None,
                    format!("{} fields, and the header has {}", line.fields.len(), head.fields.len()),
                ));
            }
            let id = Id::parse(&line.fields[0]).map_err(|e| at(line.at, Some("id"), e))?;
            let mut row = Row::new();
            for (f, &i) in t.schema.fields.iter().zip(&place) {
                let v = Value::parse(&f.ty, &line.fields[i]).map_err(|e| at(line.at, Some(&f.name), e))?;
                if v.is_none() && f.required {
                    return Err(at(line.at, Some(&f.name), "empty, and it may not be".into()));
                }
                row.push(v);
            }
            if t.rows.insert(id, row).is_some() {
                return Err(at(line.at, Some("id"), format!("{id} is there twice")));
            }
        }
        Ok(t)
    }

    /// The CSV, one way: the header, then a row each in order of id.
    pub fn write(&self) -> String {
        let mut o = String::new();
        let mut head = vec!["id".to_string()];
        head.extend(self.schema.fields.iter().map(|f| f.name.clone()));
        csv::line(&head, &mut o);
        for (id, row) in &self.rows {
            o.push_str(&self.row_line(id, row));
        }
        o
    }

    fn row_line(&self, id: &Id, row: &Row) -> String {
        let mut o = String::new();
        let mut f = vec![id.to_string()];
        f.extend(row.iter().map(|v| v.as_ref().map(Value::text).unwrap_or_default()));
        csv::line(&f, &mut o);
        o
    }

    /// A record's version: a digest of its line as written, so a keep can tell the record it
    /// began from is the one still there (`docs/plan.md`, "A record's version").
    pub fn version(&self, id: &Id) -> Option<String> {
        let row = self.rows.get(id)?;
        Some(digest(self.row_line(id, row).as_bytes()))
    }

    pub fn get(&self, id: &Id, field: &str) -> Option<&Value> {
        let i = self.schema.index(field)?;
        self.rows.get(id)?.get(i)?.as_ref()
    }

    /// A record's title, or its id when it has none.
    pub fn title(&self, id: &Id) -> String {
        self.schema
            .title
            .as_deref()
            .and_then(|t| self.get(id, t))
            .map(Value::text)
            .unwrap_or_else(|| id.to_string())
    }
}

/// FNV-1a, 64 bits, as twelve hex digits: not for secrets, only for telling two versions apart.
pub fn digest(b: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{:012x}", h >> 16)
}
