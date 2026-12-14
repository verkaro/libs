//! The engine: SQLite in memory, built from the files at every start and never saved
//! (`docs/plan.md`, "The engine"). It answers views and read-only SQL; the files stay the truth.

use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::{Value as Sv, ValueRef};
use rusqlite::{Connection, params_from_iter};

use crate::db::Database;
use crate::id::Id;
use crate::schema::Type;
use crate::table::Table;
use crate::text::sql_name;
use crate::value::{Value, unscaled};
use crate::view::{Param, Sql, param};

pub struct Engine {
    conn: Connection,
}

/// What a query gave: its columns' names and types, and its rows, every value as text, empty
/// for NULL. A column's type is its field's when it came straight from one; a column SQL made
/// is a whole number if every value was, and otherwise has none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub columns: Vec<String>,
    pub types: Vec<Option<Type>>,
    pub rows: Vec<Vec<String>>,
}

impl Answer {
    /// A table's records as an answer: the id, then every field.
    pub fn of(t: &Table, ids: impl IntoIterator<Item = Id>) -> Answer {
        let mut columns = vec!["id".to_string()];
        columns.extend(t.schema.fields.iter().map(|f| f.name.clone()));
        let mut types = vec![None];
        types.extend(t.schema.fields.iter().map(|f| Some(f.ty.clone())));
        let rows = ids
            .into_iter()
            .filter_map(|id| {
                let r = t.rows.get(&id)?;
                let mut out = vec![id.to_string()];
                out.extend(r.iter().map(|v| v.as_ref().map(Value::text).unwrap_or_default()));
                Some(out)
            })
            .collect();
        Answer { columns, types, rows }
    }
}

/// A field's column type in the engine. Tables are STRICT, so nothing of another type gets in.
fn column(ty: &Type) -> &'static str {
    match ty {
        Type::Integer | Type::Decimal { .. } | Type::YesNo => "INTEGER",
        _ => "TEXT",
    }
}

fn sql_value(v: &Option<Value>) -> Sv {
    match v.as_ref().map(param) {
        None => Sv::Null,
        Some(Param::Text(s)) => Sv::Text(s),
        Some(Param::Integer(n)) => Sv::Integer(n),
    }
}

fn bind(p: &[Param]) -> Vec<Sv> {
    p.iter()
        .map(|p| match p {
            Param::Text(s) => Sv::Text(s.clone()),
            Param::Integer(n) => Sv::Integer(*n),
        })
        .collect()
}

impl Engine {
    /// The engine, loaded from the database.
    pub fn load(db: &Database) -> Result<Engine, String> {
        let conn = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let mut e = Engine { conn };
        for t in db.tables.values() {
            e.create(t)?;
        }
        Ok(e)
    }

    fn create(&mut self, t: &Table) -> Result<(), String> {
        let mut cols = vec!["\"id\" TEXT PRIMARY KEY NOT NULL".to_string()];
        cols.extend(t.schema.fields.iter().map(|f| format!("{} {}", sql_name(&f.name), column(&f.ty))));
        let tx = self.conn.transaction().map_err(|e| e.to_string())?;
        tx.execute(&format!("DROP TABLE IF EXISTS {}", sql_name(&t.name)), []).map_err(|e| e.to_string())?;
        tx.execute(&format!("CREATE TABLE {} ({}) STRICT", sql_name(&t.name), cols.join(", ")), [])
            .map_err(|e| e.to_string())?;
        {
            let marks: Vec<String> = (1..=t.schema.fields.len() + 1).map(|i| format!("?{i}")).collect();
            let mut ins = tx
                .prepare(&format!("INSERT INTO {} VALUES ({})", sql_name(&t.name), marks.join(", ")))
                .map_err(|e| e.to_string())?;
            for (id, row) in &t.rows {
                let mut vals = vec![Sv::Text(id.to_string())];
                vals.extend(row.iter().map(sql_value));
                ins.execute(params_from_iter(vals)).map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())
    }

    /// The tables a kept change touched, loaded again from the database as it is now.
    pub fn apply(&mut self, db: &Database, tables: &[String]) -> Result<(), String> {
        for n in tables {
            match db.tables.get(n) {
                Some(t) => self.create(t)?,
                None => {
                    self.conn
                        .execute(&format!("DROP TABLE IF EXISTS {}", sql_name(n)), [])
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        Ok(())
    }

    /// The ids a view's SQL finds, in its order.
    pub fn ids(&self, sql: &Sql) -> Result<Vec<Id>, String> {
        let mut st = self.conn.prepare(&sql.text).map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params_from_iter(bind(&sql.params)), |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.map(|r| r.map_err(|e| e.to_string()).and_then(|s| Id::parse(&s))).collect()
    }

    /// SQL that only reads, from a person: refused if it would change anything. A decimal or a
    /// yes-or-no straight from a table is shown as its field shows it.
    pub fn read(&self, db: &Database, text: &str) -> Result<Answer, String> {
        // Only reading is allowed while it's prepared: SQLite counts ATTACH and VACUUM INTO as
        // reading the database, and both make files.
        self.conn.authorizer(Some(only_reading));
        let st = self.conn.prepare(text);
        self.conn.authorizer(None::<fn(AuthContext<'_>) -> Authorization>);
        let mut st = st.map_err(|e| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::AuthorizationForStatementDenied) => READ_ONLY.to_string(),
            _ => e.to_string(),
        })?;
        if !st.readonly() {
            return Err(READ_ONLY.into());
        }
        let meta: Vec<(String, Option<Type>)> = st
            .columns_with_metadata()
            .iter()
            .map(|c| {
                let ty = match (c.table_name(), c.origin_name()) {
                    (Some(t), Some(o)) => {
                        db.tables.get(t).and_then(|t| t.schema.field(o)).map(|f| f.ty.clone())
                    }
                    _ => None,
                };
                (c.name().to_string(), ty)
            })
            .collect();
        let n = meta.len();
        let mut whole = vec![true; n];
        // Read only from here to the end, whatever the statement turns out to be.
        self.conn.pragma_update(None, "query_only", true).map_err(|e| e.to_string())?;
        let out = (|| -> Result<Vec<Vec<String>>, String> {
            let mut rows = st.query([]).map_err(|e| e.to_string())?;
            let mut out = Vec::new();
            while let Some(r) = rows.next().map_err(|e| e.to_string())? {
                let mut row = Vec::with_capacity(n);
                for (i, (_, ty)) in meta.iter().enumerate() {
                    let v = r.get_ref(i).map_err(|e| e.to_string())?;
                    if !matches!(v, ValueRef::Integer(_) | ValueRef::Null) {
                        whole[i] = false;
                    }
                    row.push(shown(v, ty.as_ref()));
                }
                out.push(row);
            }
            Ok(out)
        })();
        self.conn.pragma_update(None, "query_only", false).map_err(|e| e.to_string())?;
        let rows = out?;
        let types = meta
            .iter()
            .zip(&whole)
            .map(|((_, ty), w)| {
                ty.clone().or(if *w && !rows.is_empty() { Some(Type::Integer) } else { None })
            })
            .collect();
        Ok(Answer { columns: meta.into_iter().map(|(c, _)| c).collect(), types, rows })
    }
}

const READ_ONLY: &str = "only SQL that reads, for now: SELECT, and WITH ... SELECT. A change goes through debi set, add or remove";

/// What a person's SQL may do: read tables, select, call functions, recurse. Nothing else.
fn only_reading(ctx: AuthContext<'_>) -> Authorization {
    match ctx.action {
        AuthAction::Select
        | AuthAction::Read { .. }
        | AuthAction::Function { .. }
        | AuthAction::Recursive => Authorization::Allow,
        _ => Authorization::Deny,
    }
}

fn shown(v: ValueRef, ty: Option<&Type>) -> String {
    match (v, ty) {
        (ValueRef::Null, _) => String::new(),
        (ValueRef::Integer(n), Some(Type::Decimal { places })) => unscaled(n, *places).to_string(),
        (ValueRef::Integer(n), Some(Type::YesNo)) => if n != 0 { "yes" } else { "no" }.into(),
        (ValueRef::Integer(n), _) => n.to_string(),
        (ValueRef::Real(x), _) => x.to_string(),
        (ValueRef::Text(t), _) => String::from_utf8_lossy(t).into_owned(),
        (ValueRef::Blob(_), _) => "(binary: debi keeps none)".into(),
    }
}
