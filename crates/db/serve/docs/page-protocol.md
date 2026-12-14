<!-- The protocol debi serve (crates/db/serve/src/serve.rs) speaks to its clients. -->

# Page protocol

One WebSocket at `/ws`, from `web-serve`. Every request passes `same_site` (`web-http`): a
browser's request from another site's page gets 403. Only `GET` and `HEAD`. `GET /` answers a line
of plain text (`debi serve 0.1.0: contacts, kit`), so muntin can tell the server is up; there's no
page. The server listens on this machine only (`127.0.0.1:8200`) unless `--lan` (`0.0.0.0:8200`)
or `--addr` opens it. **No passwords: the house's LAN is trusted. Not for the internet.**

This is `db-serve`'s protocol, moved here with it from debi on 2026-12-14; what a client sees didn't
change. The `docs/files.md` and `docs/plan.md` named below are debi's.

The server sends state, and clients send commands, each a JSON object on a text frame. Keys in a
message come in alphabetical order. A client that falls behind is closed, never sent part of the
state (`web-serve`); it connects again and is told everything afresh.

**A client keeps a copy of each database it opens, as files.** On opening it's sent every one of
the database's files; after every kept change, the files that changed, whole. They're the same
bytes as on the server's disk (`docs/files.md`), so the copy loads to the same database, and the
client answers its own lists, finds and read-only SQL from it. Changes go to the server, the only
writer, in the order of writing (`docs/plan.md`, "A kept change").

Version 3 (2026-12-14): `add` takes `items`, the new record's line items, made with it in one
change or none of them (till's sale and its lines). `oldest` stays 2: a version 2 client is
served fully, and only never sends `items`.
Version 2 (2026-12-02): the servers' contract (`RFC-serve-contract.md`).
`who` once a connection, in place of `by` on `open`; `server` gains `oldest` and `note`, `files`
gains `note`; `presence` has `user`, `host` and `name` in place of `by`; `set` and `remove` name
the version they began from, and so does a `view` saved over another; a stale refusal says who and
when, and its `now` is the thing as it is, not only its version; changes on disk. **`oldest` moved
to 2:** a version 1 client says no `who`, so it watches.
Version 1 (2026-11-28): the first.

`crates/db/serve/tests/server.rs`'s `page_protocol` pins what a client is told on connecting and
what the commands send back, byte for byte, in `crates/db/serve/tests/golden.txt`, with git's dates,
the host, the time zone and the server's clock fixed. Its `page_protocol_*` tests pin the contract
between clients, through the suite's test kit, in `crates/db/serve/tests/contract/`: a watcher's
change refused, stale changes refused with who and `now`, clients outside the versions, presence,
changes on disk. A change here changes those files in the same commit (`BLESS=1 cargo test -p
db-serve --test server`).

## The servers' contract

debi's own choices in it:

- **Who may change a database** is its team, in its own `debi.toml`, so it differs from database
  to database. A user is found on it by whole name, or a first name no one else has, in any case;
  a name of several words with dots for its spaces (`ada.byron`). The team holds no addresses. A
  database with no team may be changed by anyone who has said who they are. Everyone may open and
  read. `new` has no database yet, so no team.
- **A commit's author** is the team member found. With no team, the user, with `user@host` for an
  address.
- **What has a version:** a record (a digest of its row) and a view (a digest of its file). `set`
  and `remove` name the record's; `view` names the view's when saving over one.
- **Never stale:** `team` and `add` and `import` make new things and rewrite none; `restore` brings
  back a record that isn't there, and is refused if it is; `remote` sets where the database is
  pushed, and the last one wins (`push` is kept in history, the address is git's own).
- **No places that move:** records, tables and views are addressed by id or name.
- **Who and when** in a stale refusal is what the server saw since it started. For a change from
  before that, it's the commit's author and time: a name, and no machine.
- **Presence:** what a client is `on` is a record, so the key is `editing`, a table and an id. A
  watcher may say it too: it's the record it has open.
- **Undo:** none yet. When there is, it's your own (the RFC's 6).
- **Changes on disk** (the RFC's 11): below.

## Changes on disk

The server looks at each database's folder once a second, and reads it before every command that
names it. Its files changed under it (a `git pull` by hand, an editor) are read again, once
they've been still for a second, or at once before a command, so nothing is written over them.

- **Files that fit** are committed as found (`found on disk: people`), and sent: `files` (what
  differs) with `note` `changed on disk` and `remote` to everyone with it open, `server` with a
  `note` to everyone, `presence`. A change begun before is stale, `on disk`.
- **Files that don't fit** are left as they are. The database stays open as it last was, and
  nothing is written to it: `server` again, its `readOnly` saying why, by file, line and field.
  Put right, it's taken as above.
- **A closed database** (one that didn't fit when the server started) is opened when its files
  change and then fit, and `server` sent.
- A database folder new since the server started isn't seen until the next start.

## Clients

A change to the protocol says which of these has to follow:

- **The command line,** `debi` (debi's `crates/cli`), through `db_serve::Remote`, when a server is
  running for the database (`.debi/serve`) or is named (`--server`, `DEBI_SERVER`). It sends
  `who` (with `--by` or `DEBI_BY`, or the login), and every other command but `editing` and
  `close`. A change given no version names the one in the copy just opened. Against a server whose
  versions don't take in its own, it says so and sends no change. It follows version 3.
- **till** (`../office-family/till`), through `db_serve::Remote`: being planned.
- **The panel,** `debi-panel` (step 8 of `docs/plan.md`): not built. It will take `presence` and
  send `editing`.

## Server → client

On connecting, a client is sent `server`, and only that.

| `type` | What it carries |
| --- | --- |
| `server` | `version` (3), `oldest` (2: the oldest client version served fully), `build` (the crate's version), `host` (the server's machine), `you` (this client's number; only on connecting, null when sent again), `databases`: each `name`, `home` (its home's host name), `readOnly` (why nothing can be written to it, when its home is elsewhere or its files changed on disk don't fit, or null), `closed` (why, when its files don't fit, or null; then `home` is null), `tables` (how many). Sent again to everyone when `new` makes a database, or a folder changes under the server. `note`: null, or why it was sent unasked (`contacts: changed on disk`) |
| `files` | `db`, `head` (the commit it's at, twelve hex digits), `whole` (true on opening: these are all its files; false after a change: these are the ones that changed), `files`: each path to its text, or null for a file that's gone. `note`: null, or `changed on disk` |
| `remote` | `db`, `url` (git's `origin`, or null), `push` (`asked`, `auto`), `unpushed` (commits the remote hasn't had, as far as the server knows; null with no remote), `said` (the last push or pull, in words: `pushed`, `up to date`, `not pushed: …`). Sent to whoever opens it, and to everyone with it open after each change, push and pull |
| `presence` | `db`, `clients`: everyone with it open, by number: `client`, `user` and `host` (null until it has said who it is), `name` (its name on this database's team, or null), `from` (its address), `editing` (`table` and `id` of the record it's on, or null). Sent to everyone with it open when anyone opens it, closes it, leaves, says who it is with it open, or changes the record it's on. Never saved, never a lock |
| `done` | The answer to a command that worked: `text` (a change's words, `people: Tomas Vey, city changed`, or what was done, `contacts open`), `id` (the record's, for a change; else null), `notes` (anything worth saying that didn't stop it: a field from history no longer there). To the client that asked, after the `files` and `remote` it caused |
| `refused` | The answer to a command that didn't: `text`, why, in words; `now`, null, except when a change was from an older version: then it's the thing as it is, a record's `version` and `fields` (each field's text) or a view's `version` and `view` (its file), null if it's gone, and `db` with `table` and `id`, or `view`, say which. Nothing was written. To the client that asked |
| `log` | The answer to `log`: `db`, `entries`, newest first: each `commit`, `when` (`2026-11-28 12:00`), `who`, `message` |

## Client → server

`who` says who a client is, once on its connection: until it has, it only watches. Every command
but `who` and `new` names its `db`, which must be open for the client (by `open`) for anything but
`open` itself. Each gets one answer, `done`, `refused` or `log`, except `editing` and
an `import`'s parts before its last, which get none.

| What | Command | Sent back |
| --- | --- | --- |
| Say who this is: the login and the machine, each one word without `@`. `speaks`, the protocol version the client knows. `watch`: true, optional, asks only to watch | `{"cmd":"who","user":"ada","host":"tablet","speaks":3}` | `presence` for each database open; `done`: `you're ada@tablet`, or `you're ada@tablet, watching: you asked to` |
| Open a database. A watcher may | `{"cmd":"open","db":"contacts"}` | `files` (whole), `remote`, to it; `presence` to everyone with it open; `done`: `contacts open`, or `contacts open, watching: zed isn't on the team, so watches: Ada Byron, Bo Ree` |
| Close it | `{"cmd":"close","db":"contacts"}` | `presence` to the rest; `done` |
| Say which record it's on (open to read or change), or, with neither, that it's stopped. A watcher may | `{"cmd":"editing","db":"contacts","table":"people","id":"3hw9fz2c"}` | `presence`, to everyone with it open, if that changed anything. No answer |
| Add a record: each field's text as typed. `items`, optional: its line items, each a `table` (one of the record's line items tables) and its `fields`, without the field that refers to the record, which debi fills. All kept in one change, or, with anything wrong in any of them, none: the refusal names each, `phones 2, number: may not be empty` | `{"cmd":"add","db":"contacts","table":"people","fields":{"name":"Pell Arden"},"items":[{"table":"phones","fields":{"kind":"home","number":"555 0101"}}]}` | `files`, `remote` to everyone with it open; `done` with the new `id`: `people: Pell Arden added, with 1 phone` |
| Change a record's fields; `""` empties one. `from`, the version it began from, always: refused if the record has changed since | `{"cmd":"set","db":"contacts","table":"people","id":"3hw9fz2c","fields":{"city":"Bath"},"from":"f312080b9b8f"}` | as `add` |
| Remove a record, with its line items. `from`, the record's version, always | `{"cmd":"remove","db":"contacts","table":"people","id":"2b7kq4mx","from":"fb511fa5b04e"}` | as `add` |
| Bring a removed record back from history, with its line items | `{"cmd":"restore","db":"contacts","table":"people","id":"2b7kq4mx"}` | as `add` |
| Make a table, from a schema and its rows. In parts, each `csv` a whole CSV of some of the rows, under 48 KB, every part but the last with `"more":true`. Checked whole at the last, and refused whole | `{"cmd":"import","db":"contacts","table":"kit","schema":"…","csv":"id,item\n…","more":false}` | at the last: `files`, `remote`; `done` |
| Save a view, new, or over the one of that name with `from`, the version it began from | `{"cmd":"view","db":"contacts","name":"actors","view":"table = \"people\"\n…"}` | `files`, `remote`; `done` |
| Put someone on the team | `{"cmd":"team","db":"contacts","name":"Cy Moss","email":"cy@example.org"}` | `files`, `remote`; `done` |
| Set the remote, and how it pushes: `asked` (the default) or `auto`, a minute after the last change | `{"cmd":"remote","db":"contacts","url":"git@…","push":"auto"}` | `files` (when `push` changed), `remote`; `done` |
| Push, or pull, now | `{"cmd":"push","db":"contacts"}`, `{"cmd":"pull","db":"contacts"}` | `remote` (and `files` after a pull that brought any); `done` |
| The history: of the database, a table, or a record. `most`, 50 unless said, 1000 at most | `{"cmd":"log","db":"contacts","table":"people","id":"2b7kq4mx"}` | `log` |
| Make a database in the server's folder, from a template (`contacts` unless said) | `{"cmd":"new","db":"inventory","from":"empty"}` | `server` to everyone; `done` |

A message that isn't JSON, or has no `cmd`, is refused: `that isn't a command`; an unknown one,
`dance? isn't a command`; a field missing, `set needs fields`, `open needs db`.

### What a refusal says

- A watcher's change: `say who you are first: who, with a user and a host`, `zed isn't on the
  team, so watches: Ada Byron, Bo Ree`, `more than one ada on the team, so watches: say the whole
  name`, `you asked to watch: connect again to change things`, `the server is version 3, back to 2,
  and this client 1: watching only`.
- A database: `no database nowhere here`, `contacts isn't open here: open it first`, `broken is
  closed: …` (with each file, line and field that doesn't fit), `there's a contacts already`.
- Who: `user is one word without @, not "ada byron"`, `say which version you speak: who, with
  speaks`, `you're ada@tablet already: connect again to be someone else`.
- A keep: `not kept: ` and each field and why (`since: "soon" isn't a date: …`), or
  `not kept: this database's home is the-studio-pc, and this is …: here it opens read only`,
  `not kept: its files on disk don't fit, and nothing is written until they're put right: …`.
- A change from an older version, with `now`: `people 3hw9fz2c changed since you began, by
  bo@deckbox at 10:02: look at it again, then keep` (or `then remove`); `on disk at 10:02`; `the
  view actors changed since you began, …`. A view saved over one with no `from`: `there's a view
  actors already: to save over it, view needs from, the version you began from`.
- No `from`: `set needs from: the version you began from`.
- `editing`: `people has no record zzzzzzzz`, `editing needs a table and an id, or neither to stop`.
- `push`, `pull`: `no remote yet: debi remote DB URL adds one`; the remote has moved on: `the
  remote has changes this database hasn't, so nothing was pushed. …`.
