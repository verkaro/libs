# Moving debi's database engine into libs

Warren, 2026-12-14: "debi's database engine should go into libs. this way work I am doing now on
till can update the db lib that debi can use later." Written by Claude in debi's session, which
doesn't change libs (one session, one repository). Facts below are from debi at `73fafdf` (main)
and libs at `30be934`.

Where each step stands is `../office-family/HANDOFFS.md`'s, "For debi" and "For till". This is the
plan as written, before step 1.

## What moves, and what stays

| debi crate | Becomes | What it is | Depends on |
| --- | --- | --- | --- |
| `debi-core` (`crates/core`) | `db-core` | types, schemas, the SQLite engine in memory, CSV, views, layouts, import, export, templates, `Change` and `Database::apply` | rusqlite (bundled), rust_decimal, serde, serde_json, toml, yaml-rust2, getrandom |
| `debi-store` (`crates/store`) | `db-store` | a database on disk in git: the kept change's steps, the journal, recovery | `db-core`, `core-keep`, serde, toml |
| `debi-server` (`crates/server`) | `db-serve` | the page protocol: the server and `Remote`, the client till uses | `db-core`, `db-store`, `web-serve`, `web-http`, `web-ws`, `core-time`, `core-keep`, serde_json |

Stays in debi: `crates/cli` (the `debi` command), and the panel and designer when built (plan
steps 8 and 9). About 7,000 lines move, with their tests: `crates/core/tests` (db, import),
`crates/store/tests`, `crates/server/tests` with `golden.txt` and `contract/`.

`layout.rs` is structure only (no screen code), drawn as text; it moves with `db-core`.
`docs/page-protocol.md` is the protocol's description; it moves to libs with `db-serve`.

## The group: `db` (Warren, 2026-12-14)

libs' groups are a fixed list and a new one is Warren's call (libs `CLAUDE.md`, "Names"). He
chose `db`: crates `db-core`, `db-store`, `db-serve` in `crates/db/`. It goes after `web` and
before `ui`, since it uses `web` and a panel in `ui` may use it later. The order becomes `core`,
`file`, `dsp`, `room`, `hw`, `jack`, `analyze`, `web`, `db`, `ui`, `aes67`; libs' README and
`CLAUDE.md` name the new group.

## Steps

1. **libs' session:** bring the three crates in from debi at `73fafdf` with `git archive`, as
   earlier moves did; rename to `db-core`, `db-store`, `db-serve` in `crates/db/`; each gets the
   header comment, README entry, `VENDORED.md` entry and `[workspace.dependencies]` lines libs
   requires. New third-party lines: `rusqlite = { version = "0.37", features = ["bundled",
   "column_metadata", "hooks"] }`, `rust_decimal` (`default-features = false, features =
   ["std"]`), `serde_json` (`preserve_order`), `yaml-rust2 = "0.10"`, `getrandom = "0.3"`; serde
   and toml are there already. Carry debi's `[profile.dev.package]` opt-levels for
   libsqlite3-sys, rusqlite and the core crate, or the server tests pass libs' 5 s slow-test
   limit only with `FAMILY_SLOW`. Check against libs' error rule: refusals are already `String`;
   `KeepError` and `OpenError` need `Display` and `std::error::Error` if they lack them; review
   the 24 `unwrap()`s. A `CHANGES.md` line. Golden files must still match byte for byte, with
   only the crate names changed where they show.
2. **debi's session:** pin libs at that commit, depend on `db-core`, `db-store`, `db-serve`
   (`use db_core as …` or renamed paths), delete `crates/core`, `crates/store`,
   `crates/server`; the CLI's tests still pass; `CLAUDE.md`, `docs/plan.md` and `TODO.md` point
   to libs. Until then debi keeps its copies, as libs' "Moving a tool in" allows.
3. **till's session:** depend on `db-core` and `db-serve` from libs, not debi's repository (its
   open choice 3 becomes "moved into libs"); changes it needs to the engine are made in libs,
   not in debi.

## Order and timing

till can keep pinning debi's repository until step 1 is pushed; nothing waits on step 2.
Between steps 1 and 2 there are two copies, so step 2 should follow soon (libs' "One of each
thing"). debi's other open handoffs from till (send changed rows, not whole tables; `money()` in
SQL) are then libs' work in `db-serve` and `db-core`.
