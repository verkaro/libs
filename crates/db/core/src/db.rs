//! A database as its files say: `debi.toml`, the tables, the views and the layouts; read whole,
//! checked whole, and changed one kept change at a time (`docs/plan.md`, "A kept change").
//! No disk here: the store hands over the files' text and writes back what it's given.

use std::collections::{BTreeMap, BTreeSet};

use crate::config::Config;
use crate::id::Id;
use crate::layout::Layout;
use crate::schema::{Schema, Type};
use crate::table::{Misfit, Row, Table};
use crate::text::check_name;
use crate::value::Value;
use crate::view::View;

/// A database's files by their path inside its folder (`tables/people.csv`), and their text.
pub type Files = BTreeMap<String, String>;

pub const CONFIG: &str = "debi.toml";

pub fn csv_path(table: &str) -> String {
    format!("tables/{table}.csv")
}
pub fn schema_path(table: &str) -> String {
    format!("tables/{table}.toml")
}
pub fn view_path(view: &str) -> String {
    format!("views/{view}.toml")
}
pub fn layout_path(table: &str) -> String {
    format!("layouts/{table}.toml")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    pub config: Config,
    pub tables: BTreeMap<String, Table>,
    pub views: BTreeMap<String, View>,
    /// The layouts written down; a table without one is drawn by [`Layout::default_for`].
    pub layouts: BTreeMap<String, Layout>,
}

/// Where a database's files don't fit: the file, and where in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMisfit {
    pub file: String,
    pub misfit: Misfit,
}

impl std::error::Error for FileMisfit {}

impl std::fmt::Display for FileMisfit {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}: {}", self.file, self.misfit)
    }
}

/// A field's new text, as typed: empty empties it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub field: String,
    pub text: String,
}

/// A record brought back from history: its table, id and fields as they were written then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Old {
    pub table: String,
    pub id: Id,
    pub fields: Vec<(String, String)>,
}

/// A line item made with its record (`Change::Add`): its table, one of the record's line items
/// tables, and its fields as typed. The field that refers to the record is filled by debi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    pub table: String,
    pub edits: Vec<Edit>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// A record, and any line items made with it: one kept change, all of it or none.
    Add { table: String, edits: Vec<Edit>, items: Vec<NewItem> },
    /// `from` is the version the person began from; a keep from an older one is refused.
    Set { table: String, id: Id, edits: Vec<Edit>, from: Option<String> },
    /// The record and its line items.
    Remove { table: String, id: Id },
    /// A record and its line items, as found in history, the record first.
    Restore { records: Vec<Old> },
}

/// What a kept change did: the tables it touched, its commit's message, the record's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub tables: Vec<String>,
    pub message: String,
    pub id: Id,
    /// Anything worth saying that didn't stop it: a field from history no longer there.
    pub notes: Vec<String>,
}

/// Why a change wasn't kept. Nothing was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// Each field and why, or the record's own trouble when `field` is none.
    Problems(Vec<Problem>),
    /// The record changed since the person began: its version now.
    Changed { now: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub field: Option<String>,
    pub why: String,
}

impl std::error::Error for Refusal {}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Refusal::Problems(p) => {
                let s: Vec<String> = p
                    .iter()
                    .map(|p| match &p.field {
                        Some(x) => format!("{x}: {}", p.why),
                        None => p.why.clone(),
                    })
                    .collect();
                f.write_str(&s.join("\n"))
            }
            Refusal::Changed { now } => write!(
                f,
                "changed since you began, by someone else: it's version {now} now. Look at it again, then keep"
            ),
        }
    }
}

fn problem(field: Option<&str>, why: impl Into<String>) -> Refusal {
    Refusal::Problems(vec![Problem { field: field.map(Into::into), why: why.into() }])
}

impl Database {
    /// An empty database.
    pub fn new(config: Config) -> Database {
        Database { config, tables: BTreeMap::new(), views: BTreeMap::new(), layouts: BTreeMap::new() }
    }

    /// The database its files make, or every file that doesn't fit and where. Files that aren't
    /// debi's (a README, `.gitignore`) are left alone.
    pub fn load(files: &Files) -> Result<Database, Vec<FileMisfit>> {
        let mut bad = Vec::new();
        let mis = |file: &str, m: Misfit| FileMisfit { file: file.into(), misfit: m };
        let config = match files.get(CONFIG).map(|t| Config::parse(t)) {
            Some(Ok(c)) => c,
            Some(Err(e)) => return Err(vec![mis(CONFIG, Misfit::new(e))]),
            None => return Err(vec![mis(CONFIG, Misfit::new("not there: this folder isn't a database"))]),
        };
        let mut db = Database::new(config);
        let named = |dir: &str, ext: &str| -> Vec<String> {
            files
                .keys()
                .filter_map(|p| p.strip_prefix(dir)?.strip_suffix(ext).map(String::from))
                .filter(|n| !n.contains('/'))
                .collect()
        };
        for name in named("tables/", ".toml") {
            let sp = schema_path(&name);
            if let Err(e) = check_name("table", &name) {
                bad.push(mis(&sp, Misfit::new(e)));
                continue;
            }
            let schema = match Schema::parse(&files[&sp]) {
                Ok(s) => s,
                Err(e) => {
                    bad.push(mis(&sp, Misfit::new(e)));
                    continue;
                }
            };
            let cp = csv_path(&name);
            let Some(text) = files.get(&cp) else {
                bad.push(mis(&cp, Misfit::new("not there, and its schema is")));
                continue;
            };
            match Table::read(&name, schema, text) {
                Ok(t) => {
                    db.tables.insert(name, t);
                }
                Err(m) => bad.push(mis(&cp, m)),
            }
        }
        for name in named("tables/", ".csv") {
            if !files.contains_key(&schema_path(&name)) {
                bad.push(mis(&csv_path(&name), Misfit::new("no schema beside it")));
            }
        }
        if !bad.is_empty() {
            return Err(bad);
        }
        for (name, m) in db.references() {
            bad.push(mis(&csv_path(&name), m));
        }
        for name in named("views/", ".toml") {
            let p = view_path(&name);
            match View::parse(&files[&p]).and_then(|v| db.check_view(&name, &v).map(|_| v)) {
                Ok(v) => {
                    db.views.insert(name, v);
                }
                Err(e) => bad.push(mis(&p, Misfit::new(e))),
            }
        }
        for name in named("layouts/", ".toml") {
            let p = layout_path(&name);
            let Some(t) = db.tables.get(&name) else {
                bad.push(mis(&p, Misfit::new(format!("there's no table {name}"))));
                continue;
            };
            match Layout::parse(&files[&p]) {
                Ok(l) => {
                    let wrong = l.check(&t.schema, |i| db.items_schema(&name, i), &name);
                    if wrong.is_empty() {
                        db.layouts.insert(name, l);
                    } else {
                        for w in wrong {
                            bad.push(mis(&p, Misfit::new(w)));
                        }
                    }
                }
                Err(e) => bad.push(mis(&p, Misfit::new(e))),
            }
        }
        if bad.is_empty() { Ok(db) } else { Err(bad) }
    }

    /// Every file of the database, as it's written: the same database, the same bytes.
    pub fn files(&self) -> Files {
        let mut f = Files::new();
        f.insert(CONFIG.into(), self.config.write());
        for (n, t) in &self.tables {
            f.insert(schema_path(n), t.schema.write());
            f.insert(csv_path(n), t.write());
        }
        for (n, v) in &self.views {
            f.insert(view_path(n), v.write());
        }
        for (n, l) in &self.layouts {
            f.insert(layout_path(n), l.write());
        }
        f
    }

    pub fn table(&self, name: &str) -> Result<&Table, String> {
        self.tables.get(name).ok_or_else(|| {
            let have: Vec<&str> = self.tables.keys().map(String::as_str).collect();
            if have.is_empty() {
                format!("no table {name}: this database has none yet")
            } else {
                format!("no table {name}; there's {}", have.join(", "))
            }
        })
    }

    /// The tables whose records are line items of `table`: the table, and its field that refers.
    pub fn items_tables(&self, table: &str) -> Vec<(&str, &str)> {
        self.tables
            .iter()
            .filter_map(|(n, t)| match t.schema.items_of() {
                Some((f, of)) if of == table => Some((n.as_str(), f.name.as_str())),
                _ => None,
            })
            .collect()
    }

    fn items_schema(&self, table: &str, items: &str) -> Option<Schema> {
        self.items_tables(table)
            .iter()
            .find(|(n, _)| *n == items)
            .map(|(n, _)| self.tables[*n].schema.clone())
    }

    /// The layout a table is drawn by: its own, or one made from its schema.
    pub fn layout(&self, table: &str) -> Option<Layout> {
        if let Some(l) = self.layouts.get(table) {
            return Some(l.clone());
        }
        let t = self.tables.get(table)?;
        let items: Vec<(String, Schema)> = self
            .items_tables(table)
            .iter()
            .map(|(n, _)| (n.to_string(), self.tables[*n].schema.clone()))
            .collect();
        Some(Layout::default_for(&t.schema, &items))
    }

    pub fn check_view(&self, name: &str, v: &View) -> Result<(), String> {
        crate::text::check_view_name(name)?;
        if self.tables.contains_key(name) {
            return Err(format!("{name} is a table's name; a view needs one of its own"));
        }
        let t = self.table(&v.table)?;
        v.compile(&t.schema).map(|_| ())
    }

    /// Every reference that points nowhere, said in words: for a table put in whole.
    pub fn misfits(&self) -> Vec<String> {
        self.references()
            .into_iter()
            .map(|(t, m)| format!("{t}: {}{}", m.field.map(|f| format!("{f}: ")).unwrap_or_default(), m.why))
            .collect()
    }

    /// Every reference that points nowhere, and every schema's reference to a table that isn't.
    fn references(&self) -> Vec<(String, Misfit)> {
        let mut bad = Vec::new();
        for (name, t) in &self.tables {
            let mut items = 0;
            for (i, f) in t.schema.fields.iter().enumerate() {
                let Type::Reference { table: to, items: is } = &f.ty else { continue };
                if *is {
                    items += 1;
                    if to == name {
                        bad.push((
                            name.clone(),
                            Misfit {
                                line: None,
                                field: Some(f.name.clone()),
                                why: "a table can't be its own line items".into(),
                            },
                        ));
                    }
                }
                let Some(target) = self.tables.get(to) else {
                    bad.push((
                        name.clone(),
                        Misfit {
                            line: None,
                            field: Some(f.name.clone()),
                            why: format!("refers to {to}, and there's no table {to}"),
                        },
                    ));
                    continue;
                };
                for (id, row) in &t.rows {
                    if let Some(Value::Ref(r)) = &row[i]
                        && !target.rows.contains_key(r)
                    {
                        bad.push((
                            name.clone(),
                            Misfit {
                                line: None,
                                field: Some(f.name.clone()),
                                why: format!("record {id} refers to {r} of {to}, and there's no such record"),
                            },
                        ));
                    }
                }
            }
            if items > 1 {
                bad.push((
                    name.clone(),
                    Misfit::new("line items of more than one table; a table is one record's line items"),
                ));
            }
        }
        bad
    }

    /// The references typed for a new record that point nowhere. Said here, by the field typed,
    /// with every other problem: `references` could only name the record by an id never kept.
    fn nowhere<'a>(&'a self, schema: &'a Schema, edits: &'a [Edit]) -> impl Iterator<Item = Problem> + 'a {
        edits.iter().filter_map(|e| {
            let ty = &schema.field(&e.field)?.ty;
            let Type::Reference { table: to, .. } = ty else { return None };
            let Ok(Some(Value::Ref(r))) = Value::parse(ty, &e.text) else { return None };
            (!self.tables.get(to)?.rows.contains_key(&r)).then(|| Problem {
                field: Some(e.field.clone()),
                why: format!("refers to {r} of {to}, and there's no such record"),
            })
        })
    }

    /// The change applied, checked as a whole: kept, or refused with nothing changed.
    pub fn apply(&mut self, change: &Change) -> Result<Kept, Refusal> {
        let mut next = self.clone();
        let kept = next.apply_unchecked(change)?;
        let wrong = next.references();
        if !wrong.is_empty() {
            return Err(Refusal::Problems(
                wrong.into_iter().map(|(_, m)| Problem { field: m.field, why: m.why }).collect(),
            ));
        }
        *self = next;
        Ok(kept)
    }

    fn apply_unchecked(&mut self, change: &Change) -> Result<Kept, Refusal> {
        match change {
            Change::Add { table, edits, items } => {
                let t =
                    self.tables.get(table).ok_or_else(|| problem(None, self.table(table).unwrap_err()))?;
                let id = Id::new(|i| t.rows.contains_key(i));
                let t_schema = t.schema.clone();
                let row = vec![None; t_schema.fields.len()];
                // The record's own problems and every item's, said together.
                let mut wrong = Vec::new();
                match edited(&t_schema, row, edits, true) {
                    Ok(row) => {
                        self.tables.get_mut(table).unwrap().rows.insert(id, row);
                    }
                    Err(Refusal::Problems(p)) => wrong.extend(p),
                    Err(r) => return Err(r),
                }
                wrong.extend(self.nowhere(&t_schema, edits));
                let mut touched = BTreeSet::from([table.clone()]);
                let mut made: BTreeMap<String, usize> = BTreeMap::new();
                let theirs: Vec<(String, String)> =
                    self.items_tables(table).into_iter().map(|(n, f)| (n.into(), f.into())).collect();
                for item in items {
                    let n = made.entry(item.table.clone()).or_default();
                    *n += 1;
                    let at = format!("{} {}", item.table, n);
                    let Some((_, by)) = theirs.iter().find(|(n, _)| *n == item.table) else {
                        let why = if theirs.is_empty() {
                            format!("{table} has no line items")
                        } else {
                            let names: Vec<&str> = theirs.iter().map(|(n, _)| n.as_str()).collect();
                            format!("not line items of {table}; its line items are {}", and_list(&names))
                        };
                        wrong.push(Problem { field: Some(at), why });
                        continue;
                    };
                    if item.edits.iter().any(|e| &e.field == by) {
                        wrong.push(Problem {
                            field: Some(format!("{at}, {by}")),
                            why: "filled by debi with the new record".into(),
                        });
                        continue;
                    }
                    let it = &self.tables[&item.table];
                    wrong.extend(
                        self.nowhere(&it.schema, &item.edits)
                            .map(|p| Problem { field: p.field.map(|f| format!("{at}, {f}")), why: p.why }),
                    );
                    let mut edits = item.edits.clone();
                    edits.push(Edit { field: by.clone(), text: id.to_string() });
                    match edited(&it.schema, vec![None; it.schema.fields.len()], &edits, true) {
                        Ok(row) => {
                            let t = self.tables.get_mut(&item.table).unwrap();
                            let iid = Id::new(|i| t.rows.contains_key(i));
                            t.rows.insert(iid, row);
                            touched.insert(item.table.clone());
                        }
                        Err(Refusal::Problems(p)) => wrong.extend(p.into_iter().map(|p| Problem {
                            field: Some(match p.field {
                                Some(f) => format!("{at}, {f}"),
                                None => at.clone(),
                            }),
                            why: p.why,
                        })),
                        Err(r) => return Err(r),
                    }
                }
                if !wrong.is_empty() {
                    return Err(Refusal::Problems(wrong));
                }
                let what = self.said(table, &id);
                let mut message = format!("{table}: {what} added");
                let with: Vec<String> = made.iter().map(|(n, c)| count(*c, n)).collect();
                if !with.is_empty() {
                    message.push_str(&format!(
                        ", with {}",
                        and_list(&with.iter().map(String::as_str).collect::<Vec<_>>())
                    ));
                }
                Ok(Kept { tables: touched.into_iter().collect(), message, id, notes: vec![] })
            }
            Change::Set { table, id, edits, from } => {
                let t =
                    self.tables.get(table).ok_or_else(|| problem(None, self.table(table).unwrap_err()))?;
                let Some(row) = t.rows.get(id) else {
                    return Err(problem(None, format!("{table} has no record {id}")));
                };
                if let Some(v) = from {
                    let now = t.version(id).unwrap();
                    if &now != v {
                        return Err(Refusal::Changed { now });
                    }
                }
                let new = edited(&t.schema, row.clone(), edits, false)?;
                let changed: Vec<&str> = t
                    .schema
                    .fields
                    .iter()
                    .zip(row.iter().zip(&new))
                    .filter(|(_, (a, b))| a != b)
                    .map(|(f, _)| f.name.as_str())
                    .collect();
                if changed.is_empty() {
                    return Err(problem(None, "nothing changed: every field is as it was"));
                }
                let fields = and_list(&changed);
                self.tables.get_mut(table).unwrap().rows.insert(*id, new);
                let what = self.said(table, id);
                Ok(Kept {
                    tables: vec![table.clone()],
                    message: format!("{table}: {what}, {fields} changed"),
                    id: *id,
                    notes: vec![],
                })
            }
            Change::Remove { table, id } => {
                let t = self.table(table).map_err(|e| problem(None, e))?;
                if !t.rows.contains_key(id) {
                    return Err(problem(None, format!("{table} has no record {id}")));
                }
                let what = self.said(table, id);
                let mut gone: BTreeMap<String, BTreeSet<Id>> = BTreeMap::new();
                self.gather(table, *id, &mut gone);
                // Anything else that refers to what's going keeps it here.
                let mut held = Vec::new();
                for (n, t) in &self.tables {
                    for (i, f) in t.schema.fields.iter().enumerate() {
                        let Type::Reference { table: to, .. } = &f.ty else { continue };
                        let Some(going) = gone.get(to) else { continue };
                        for (rid, row) in &t.rows {
                            if gone.get(n).is_some_and(|g| g.contains(rid)) {
                                continue;
                            }
                            if let Some(Value::Ref(r)) = &row[i]
                                && going.contains(r)
                            {
                                held.push(format!(
                                    "{} of {n} refers to it, by {}",
                                    self.tables[n].title(rid),
                                    f.name
                                ));
                            }
                        }
                    }
                }
                if !held.is_empty() {
                    return Err(Refusal::Problems(
                        held.into_iter().map(|why| Problem { field: None, why }).collect(),
                    ));
                }
                let mut with = Vec::new();
                for (n, ids) in &gone {
                    let t = self.tables.get_mut(n).unwrap();
                    for i in ids {
                        t.rows.remove(i);
                    }
                    if n != table {
                        with.push(count(ids.len(), n));
                    }
                }
                let mut message = format!("{table}: {what} removed");
                if !with.is_empty() {
                    message.push_str(&format!(
                        ", with {}",
                        and_list(&with.iter().map(String::as_str).collect::<Vec<_>>())
                    ));
                }
                Ok(Kept { tables: gone.into_keys().collect(), message, id: *id, notes: vec![] })
            }
            Change::Restore { records } => {
                let Some(first) = records.first() else {
                    return Err(problem(None, "nothing to restore"));
                };
                let mut notes = Vec::new();
                let mut touched = BTreeSet::new();
                let mut items: BTreeMap<String, usize> = BTreeMap::new();
                for o in records {
                    let t = self.tables.get(&o.table).ok_or_else(|| {
                        problem(None, format!("{} was a table then, and isn't now", o.table))
                    })?;
                    if t.rows.contains_key(&o.id) {
                        return Err(problem(
                            None,
                            format!("{} of {} is there now; a restore never goes over it", o.id, o.table),
                        ));
                    }
                    let mut edits = Vec::new();
                    for (f, v) in &o.fields {
                        if t.schema.field(f).is_some() {
                            edits.push(Edit { field: f.clone(), text: v.clone() });
                        } else if !v.is_empty() {
                            notes.push(format!(
                                "{} of {}: {f} was {v:?}, and {} has no {f} now",
                                o.id, o.table, o.table
                            ));
                        }
                    }
                    let row = edited(&t.schema, vec![None; t.schema.fields.len()], &edits, true)?;
                    self.tables.get_mut(&o.table).unwrap().rows.insert(o.id, row);
                    touched.insert(o.table.clone());
                    if o.table != first.table {
                        *items.entry(o.table.clone()).or_default() += 1;
                    }
                }
                let what = self.said(&first.table, &first.id);
                let mut message = format!("{}: {what} restored", first.table);
                let with: Vec<String> = items.iter().map(|(n, c)| count(*c, n)).collect();
                if !with.is_empty() {
                    message.push_str(&format!(
                        ", with {}",
                        and_list(&with.iter().map(String::as_str).collect::<Vec<_>>())
                    ));
                }
                Ok(Kept { tables: touched.into_iter().collect(), message, id: first.id, notes })
            }
        }
    }

    /// A record and, below it, its line items, by table.
    fn gather(&self, table: &str, id: Id, into: &mut BTreeMap<String, BTreeSet<Id>>) {
        if !into.entry(table.into()).or_default().insert(id) {
            return;
        }
        for (items, by) in self.items_tables(table) {
            let t = &self.tables[items];
            let i = t.schema.index(by).unwrap();
            let mine: Vec<Id> =
                t.rows.iter().filter(|(_, r)| r[i] == Some(Value::Ref(id))).map(|(k, _)| *k).collect();
            for k in mine {
                self.gather(items, k, into);
            }
        }
    }

    /// The records of `items` that are line items of `id`, in order of id.
    pub fn items_of(&self, items: &str, id: &Id) -> Vec<Id> {
        let Some(t) = self.tables.get(items) else { return vec![] };
        let Some((f, _)) = t.schema.items_of() else { return vec![] };
        let i = t.schema.index(&f.name).unwrap();
        t.rows.iter().filter(|(_, r)| r[i] == Some(Value::Ref(*id))).map(|(k, _)| *k).collect()
    }

    /// How a record is named in words: its title, or, for a line item with none, whose it is.
    pub fn said(&self, table: &str, id: &Id) -> String {
        let t = &self.tables[table];
        if t.schema.title.is_some() {
            return t.title(id);
        }
        if let Some((f, of)) = t.schema.items_of()
            && let Some(Value::Ref(p)) = t.get(id, &f.name)
            && self.tables.contains_key(of)
        {
            return format!("one of {}'s", self.said(of, p));
        }
        id.to_string()
    }

    /// A field's value as a person reads it: a reference by the title of what it names.
    pub fn shown(&self, table: &str, id: &Id, field: &str) -> String {
        let t = &self.tables[table];
        match (t.get(id, field), t.schema.field(field).map(|f| &f.ty)) {
            (None, _) => String::new(),
            (Some(Value::Ref(r)), Some(Type::Reference { table: to, .. }))
                if self.tables.contains_key(to) =>
            {
                self.said(to, r)
            }
            (Some(v), _) => v.text(),
        }
    }
}

/// A row with the edits made: every field named checked, a required one kept filled.
fn edited(schema: &Schema, mut row: Row, edits: &[Edit], new: bool) -> Result<Row, Refusal> {
    let mut wrong = Vec::new();
    let mut named = BTreeSet::new();
    for e in edits {
        if e.field == "id" {
            wrong.push(Problem { field: Some("id".into()), why: "given by debi, never changed".into() });
            continue;
        }
        let Some(i) = schema.index(&e.field) else {
            let have: Vec<&str> = schema.fields.iter().map(|f| f.name.as_str()).collect();
            wrong.push(Problem {
                field: Some(e.field.clone()),
                why: format!("no such field; there's {}", have.join(", ")),
            });
            continue;
        };
        if !named.insert(&e.field) {
            wrong.push(Problem { field: Some(e.field.clone()), why: "given twice".into() });
            continue;
        }
        match Value::parse(&schema.fields[i].ty, &e.text) {
            Ok(v) => row[i] = v,
            Err(why) => wrong.push(Problem { field: Some(e.field.clone()), why }),
        }
    }
    for (f, v) in schema.fields.iter().zip(&row) {
        if f.required
            && v.is_none()
            && (new || named.contains(&f.name))
            && !wrong.iter().any(|p| p.field.as_deref() == Some(&f.name))
        {
            wrong.push(Problem { field: Some(f.name.clone()), why: "may not be empty".into() });
        }
    }
    if wrong.is_empty() { Ok(row) } else { Err(Refusal::Problems(wrong)) }
}

/// `a`, `a and b`, `a, b and c`.
pub fn and_list(xs: &[&str]) -> String {
    match xs {
        [] => String::new(),
        [a] => a.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// `1 phone`, `2 phones`: a table's name is its records in the plural.
fn count(n: usize, table: &str) -> String {
    if n == 1 { format!("1 {}", table.strip_suffix('s').unwrap_or(table)) } else { format!("{n} {table}") }
}
