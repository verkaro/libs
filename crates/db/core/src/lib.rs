//! debi's database, with no disk, no network and no git: what a database is, how it's written
//! one way, how a change is checked, and the engine that answers questions of it. The store
//! (`db-store`) puts it on disk; the command line and the server use both.
//!
//! Moved from debi at `73fafdf13c15e1c53b9e5a3d9c4ab1826184cdb2` on 2026-12-14, when Warren
//! made debi's database engine the family's, so that till's work on it reaches debi. `debi.toml`,
//! `.debi/` and the names in messages are what's on disk and on the wire, and stay. The
//! `docs/plan.md` and `docs/files.md` its comments name are debi's.

pub mod config;
pub mod csv;
pub mod db;
pub mod engine;
pub mod export;
pub mod id;
pub mod import;
pub mod layout;
pub mod schema;
pub mod table;
pub mod template;
pub mod text;
pub mod value;
pub mod view;

pub use config::{Config, Person, Push};
pub use db::{Change, Database, Edit, Files, Kept, NewItem, Old, Problem, Refusal};
pub use engine::{Answer, Engine};
pub use id::Id;
pub use layout::Layout;
pub use schema::{Field, Schema, Type};
pub use table::Table;
pub use value::Value;
pub use view::{Filter, How, Sort, View};
