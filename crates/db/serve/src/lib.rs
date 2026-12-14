//! `debi serve`: the home of one or more databases on the LAN, and the client that talks to it
//! (this crate's `docs/page-protocol.md`). One server is a database's only writer; every client keeps a copy
//! of its files, sent whole on opening and again as each kept change touches them, and answers
//! its own questions from that copy. Changes go to the server, in the order of writing.
//!
//! Moved from debi at `73fafdf13c15e1c53b9e5a3d9c4ab1826184cdb2` on 2026-12-14, when Warren
//! made debi's database engine the family's, so that till's work on it reaches debi. `debi.toml`,
//! `.debi/` and the names in messages are what's on disk and on the wire, and stay. The
//! `docs/plan.md` and `docs/files.md` its comments name are debi's.

pub mod client;
mod serve;

pub use client::{Mirror, Present, Remote, Reply};
pub use serve::{Debi, Running, default_addr, load, start};

use serde_json::Value;

/// The page protocol's version, in the first message a client gets. Moved on any change a
/// client could see.
pub const VERSION: u32 = 3;
/// The oldest client version served fully (the servers' contract, 9). A version 1 client says
/// no `who`, so it can only watch.
pub const OLDEST: u32 = 2;
/// `debi serve`'s port, unless told another (Claude, 2026-11-28: none of the family's uses it).
pub const PORT: u16 = 8200;
/// The most CSV a part of an import carries, under what a client may send in one message.
pub const PART: usize = 48 << 10;
/// Where a running server writes its address in each database it serves, for the command line
/// on the same machine to find it.
pub const SERVE_FILE: &str = ".debi/serve";

/// A message as it goes on the wire: JSON, its keys in alphabetical order at every depth.
pub fn wire(v: Value) -> String {
    sorted(v).to_string()
}

fn sorted(v: Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut kv: Vec<(String, Value)> = m.into_iter().collect();
            kv.sort_by(|a, b| a.0.cmp(&b.0));
            Value::Object(kv.into_iter().map(|(k, v)| (k, sorted(v))).collect())
        }
        Value::Array(a) => Value::Array(a.into_iter().map(sorted).collect()),
        o => o,
    }
}
