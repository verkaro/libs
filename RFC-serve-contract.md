# RFC: the servers' contract, and as-serve's part of it

From a suite session, 2026-12-01, at Warren's asking ("take the time to write that contract so
future development has authority worked out"). Written from the family's brief,
`../ServeContract.md`, whose ten questions Warren settled the same day, all as recommended. The
brief has the reasons and the survey of the four servers built on `as-serve` (folio v2, debi v1,
callboard v1, vkro `config` v3). This is the contract itself, and what `as-serve` builds for it.
Nothing is built yet: Warren reads this first.

**The contract (1 to 11) is settled.** **The five questions at the end, how `as-serve` holds its
part, were settled 2026-12-01 (Warren): all as recommended.** So `speaks` in `who` (Question 5) is
part of the contract, in 2, 3 and 9.

## What's there

`as-serve` (`crates/serve`, 2026-11-09) is the listener, each connection's checks, the clients and
what's sent to them, and a tick. A tool brings its own through `Tool`: `hello`, `command`,
`refusal`, `left`, `tick`, `get`, `note`. A client has a number (`Id`) and an address
(`Joining::from`). The crate knows no JSON: each tool writes its own messages, with serde_json.

What every server then writes again for itself:

| | Where it lives today |
|---|---|
| Each client's address, who it said it is, whether it may change | callboard's `peers` (`Peer`: `from`, `who`, `board`); vkro's `may` and `from` maps; debi's clients with `by` |
| The list that may change | callboard's `team` in `callboard.toml`; vkro's `--controller`; debi's `team` in the database's own files |
| A watcher's refusal | callboard: `zed isn't on the team, so watches: ada, bo`; vkro its own; debi `"Nobody" isn't on the team: …` |
| A stale refusal's words | callboard with who and when; debi `by someone else` |
| Presence | debi alone |

Already common to all four, and not repeated below: a documented protocol with an integer
`version` and a golden test, `page_protocol`; one answer a command, `done` or `refused`; refused
means nothing changed; refusals in words; a client that falls behind is closed and reconnects to
the whole state; no passwords, a trusted LAN, not for the internet.

## The contract

Every server in the family holds to this. A tool one person works at (the deck, BRR, Tape, ducky,
irma, like110) takes 10 and the common rules, its first message carries `version`, and its panel
says when the server speaks another. It takes the rest only when a second person, or a second
machine, is wanted at it (Warren, 2026-12-13; "Amended", at the end). Message names below are the protocol's; a tool's own fields go beside them.

### 1. The first message

Whatever its type is called (`server`, `config`), the first message a client gets carries:

- `version`: the protocol this server speaks
- `oldest`: the oldest client version it still serves fully (9)
- `build`: the crate's version
- `host`: the server's machine
- `you`: this client's number; null when the message is sent again

### 2. Who a client is

A client says who it is once on each connection, before it changes anything:

```json
{"cmd":"who","user":"ada","host":"tablet","speaks":3}
```

- `user` and `host` are each one word without `@`. The panel and the command line send the login
  and the hostname. A page asks once on each device and keeps the answer.
- `speaks` is the protocol version the client knows (9).
- `"watch":true`, optional, asks to be held to watching (3).

The server also has the address it came from. Until a client has said who it is, it watches. A
`who` is a claim, not proof: the LAN is trusted, and a name is checked only against the list (3).

The answer is `done`, saying who and whether it watches: `you're ada@tablet`, or
`you're zed@tablet, watching: zed isn't on the team (ada, bo)`.

### 3. Watching and changing

Every client may watch. Whether it may change is the server's to decide, never the client's, from
one list in the server's settings. Its entries are names, addresses, or both. An empty list, or
none, means anyone who has said who they are. A client watches when:

- it hasn't said who it is: `say who you are first: who, with a user and a host`
- it isn't on the list: `zed isn't on the team, so watches: ada, bo`
- it asked to watch: `you asked to watch`
- its version is outside the server's (9): `the server is version 4, back to 3, and this client
  2: watching only`
- the tool says so, for its own reason (debi away from a database's home: read only)

A change from a watcher is refused with those words. The server holds a client to watching even
if its panel ignores keys too, so a stray key on a quarter screen changes nothing.

### 4. Two on one thing: the revision rule

- **Everything two people can change has a version, sent with it.** The version is the server's,
  opaque to a client, compared only for equality: a commit for debi, a `seq` for callboard. How
  fine is the tool's: a record, a card, a cell.
- **A change that rewrites a thing names the version it began from.** If the thing has changed
  since, the change is refused and nothing is written. `refused` then carries `now`, the thing as
  it is now, and its words say who changed it and when.
- **One shape of words**, callboard's:
  `<what> changed since you began, by <user>@<host> at <time>: look at it again, then <verb>`,
  as in `5msp changed since you began, by bo@deckbox at 10:02: look at it again, then edit`.
  A change found on disk (11) is `… changed since you began, on disk at 10:02: …`.
- **No merging, no locks.** A gone client leaves nothing held.
- **A change may be declared never stale,** where the last one winning is right and the history
  keeps both (callboard's `move`). The protocol document says which, and why.

### 5. Places that move

A tool that addresses by place (folio's `B7`, any list of lines) gives its **structure** a
version too: rows and columns put in or taken out, sorts, sheets. A change by place names the
structure's version as well as the thing's. A structure changed since refuses it, in 4's words:
`rows changed since you began, by bo@deckbox at 10:02: look at it again, then set`. Places are
never translated; that waits for real use to find the refusals a nuisance. folio proves it first.

### 6. Undo is your own

Undo takes back **your own** last change, as a new change against what is there now. It's refused
if someone has changed that thing since, in 4's words. It never rewinds another's change. The
server keeps each `user@host`'s undo while it runs, so a reconnect keeps it, and two windows as
the same `user@host` share one.

### 7. Presence

`presence` is reserved for every tool. A server may send it for a thing that's open: each
client's number (`client`), `user`, `host`, `from`, and what it's `on`, in the tool's terms
(debi's table and record). A client says what it's on with `{"cmd":"editing", …}`, or with none
of its fields to stop. Presence is never saved, never in a file, never a lock, and gone when the
client goes. Drawing it is each panel's choice.

### 8. Size

`as-ws` caps a message at 64 KB. A thing is sent whole on opening, in parts with `"more":true`
where it won't fit, and after that what changed. A window onto something large, asked for as it
scrolls, is a tool's, when one needs it. folio's whole workbook after each change is allowed
while workbooks are small, and is the first thing to change when one nears the cap.

### 9. Versions

The first message carries `version` and `oldest`; `who` carries `speaks`.

| `speaks` | |
|---|---|
| From `oldest` to `version` | It works |
| Under `oldest`, or above `version` | It watches only, and says so; the server holds it to that |

A protocol document's version line says whether each version moved `oldest`. A client also
checks on its own, from the first message, so it says why before it has sent anything.

### 10. A machine on its own

Every server starts by hand, on any machine, against a folder of its own, with no network, no
other server and no service manager. A service file is a way to start the same command, never the
only way. A client names a server with `--server host:port`; the one on this machine is the
default. Identity never needs a central place. Sync between machines is git's, outside the
server, and a server never needs to know it's synced (Warren, 2026-12-01).

### 11. Changes on disk

A server notices its files changed under it (a `git pull`, the command line, a hand) without
waiting for a command. It reads them, gives what changed new versions, and sends it unasked with a
`note` saying why. A change begun before that is stale by 4, with the words "on disk".

## What stays each tool's

- What a thing is, the form of its versions, how fine they are, and keeping them.
- Which changes are never stale (4), and whether it addresses by place (5).
- Undo's stack (6): what a change is, and what takes it back.
- What `on` means in presence, and whether its panel draws it (7).
- Parts and windows of large state (8).
- Its messages on the wire, and the key its list goes by in its settings (`team`, `--controller`).

## as-serve's part

What every server would otherwise write again. `as-serve` stays free of JSON (Question 1): it
keeps the bookkeeping and the words, and a tool parses `who` and writes `presence` with its own
serde_json. Each piece lives in the tool's state, so the lock order stays as it is: the tool's
state first, then the clients.

**s1: who, the list, the words.** Pure, with tests.

```rust
pub struct Who { pub user: String, pub host: String }       // Display: ada@tablet
impl Who { pub fn new(user: &str, host: &str) -> Result<Who, String> }  // one word, no @

pub struct May { /* names and addresses */ }
impl May {
    pub fn new(list: &[String]) -> Result<May, String>;     // an address is one that parses as an IP
    pub fn anyone(&self) -> bool;
}

pub struct Versions { pub version: u32, pub oldest: u32 }
impl Versions { pub fn check(&self, speaks: u32) -> Result<(), String> }   // the words of 3

pub enum By<'a> { Client(&'a Who), Disk }
pub fn stale(what: &str, by: By, at: SystemTime, verb: &str) -> String;
```

`stale`'s time is `10:02` today and `2026-11-30 10:02` before, through `as-localtime`, which
`as-serve` then takes as a dependency.

**s2: the people.** Each client's bookkeeping, generic over what the tool keeps for it (a board
open, a database), replacing callboard's `peers` and vkro's two maps.

```rust
pub struct People<P> { /* by Id: from, who, watching and why, on, P */ }
impl<P: Default> People<P> {
    pub fn new(may: May, versions: Versions) -> People<P>;
    pub fn join(&mut self, j: &Joining);                     // in hello
    pub fn who(&mut self, id: Id, who: Who, speaks: u32, watch: bool) -> Result<String, String>;
    pub fn may_change(&self, id: Id) -> Result<&Who, String>;   // the watcher's words
    pub fn may(&self, id: Id) -> bool;                       // for vkro's `control` in its config
    pub fn on(&mut self, id: Id, on: Option<String>) -> bool;   // true when presence changed
    pub fn present(&self) -> impl Iterator<Item = Present<'_>>;  // client, user, host, from, on
    pub fn get_mut(&mut self, id: Id) -> Option<&mut P>;
    pub fn iter(&self) -> impl Iterator<Item = (Id, &P)>;
    pub fn left(&mut self, id: Id) -> bool;                  // in Tool::left; true when presence changed
}
```

A second `who` on one connection is refused (Question 4). Before `who`, a client is in `People`
with its address alone, and watches. vkro keeps its own address check until it takes `who`.

**s3: the test kit,** `as_serve::kit`, behind a feature a tool turns on in its dev-dependencies:
a server on `127.0.0.1:0` in a thread, any number of clients on `as_ws::client`, `send`, `next`
with a timeout, and a transcript of who sent and got what, written as text for a golden file.
`as-serve`'s own tests use it on a small fixture `Tool`: a list of lines, addressed by place,
with a structure version, so 2 to 7 and 9 are proved in the suite before any tool takes them.

**s4: the folder watch,** `as_serve::Watch`, if one fits folio's folder, debi's repository and
callboard's boards (Question 3). It looks on the tick: each file's size and modified time, under
a folder, past the names it's told to pass over (`.git`). `look()` gives the paths changed since
the last look. The tool says what it wrote itself (`wrote(path)`), so its own writes don't come
back as news. If one doesn't fit all three, a tool keeps its own, to 11.

Each step comes with its `CHANGES.md` lines, its README entry where it adds a module, and nothing
else of the suite changed: the existing `Tool` and `Joining` stay as they are, so no tool
patched here breaks.

## What proves it

- `as-serve`'s tests: `Who`'s words, `May` with names and addresses and empty, `Versions` at each
  edge, `stale`'s time today and before; `People` through who, watching, presence's coming and
  going, and leaving.
- On the kit's fixture, golden transcripts of two clients: a watcher's change refused; a stale
  change refused, with who and `now`; a change by place refused after a line put in above it; an
  undo refused because the other changed the thing since; a client below `oldest` held to
  watching; a client above `version` the same.
- The folder watch on a scratch folder: a file written by hand found, one the tool wrote passed
  over, `.git` passed over.
- `../family.sh check suite-audio-libs`, so the four servers patched here still pass untouched.
- Then each tool's `page_protocol` gains the same transcripts, on its own things, as it takes
  the contract.

## The order

1. Warren reads this, and answers the questions below.
2. s1 to s4 here, each with tests and its `CHANGES.md` lines, then pushed.
3. callboard takes it first: `oldest`, `speaks`, presence, `People` for its `peers`.
4. debi: `who` once in place of `by` on `open` (its team's names find a member as `by` does now),
   who and when in its stale words, `oldest`, `People`.
5. folio: identity, versions on cells and its structure, its own undo, the folder watch, parts.
6. vkro, at its next protocol change: `who` beside its addresses.
7. `STYLE.md` takes what a watcher's panel shows (`watching` in the status line) and how a stale
   refusal is drawn. That's the family's session's.

**Not in this contract:** passwords, tokens or the internet; merging inside a thing; locks; a
description of tables (Frictionless Data, folio's decision 11); the info-column key (`STYLE.md`'s).

## Questions for Warren

The brief settled what the contract says. These are how `as-serve` holds it. Each has a
recommendation.

1. **No JSON in `as-serve`.** It keeps who, the list, presence's bookkeeping and the words; the
   tool parses `who` and writes `presence` itself. The suite has no serde_json, and each tool's
   messages stay its own (vkro's first message is `config`, the others' `server`). The cost is a
   few lines alike in each tool. Recommended: yes. The other way is serde_json added to the suite
   and `as-serve` answering `who` itself.
2. **One list, names and addresses told apart by form.** An entry that parses as an IP address is
   an address, matched exactly (no ranges); anything else is a name. A client may change if its
   name or its address is on the list. The key the list goes by stays the tool's (`team`,
   `--controller`). Recommended: yes.
3. **The folder watch looks on the tick,** rather than through inotify: no dependency, any
   filesystem, a second's delay at most, and the tools' folders are small. Recommended: yes.
4. **`who` once means once.** A second `who` on the same connection is refused (`you're ada@tablet
   already: connect again to be someone else`), so undo and presence never change hands mid-way.
   callboard today takes a second one over the first. Recommended: yes, and callboard follows
   when it takes the contract.
5. **`speaks` in `who`, and the server holds the client to it.** The brief had the client choose
   to watch outside the versions. With `speaks` the server holds it too, as 3 already does for the
   list, so an old panel with a fault can't change anything. A `who` without `speaks` is refused,
   so a client older than the contract watches, which is what 9 asks. Recommended: yes.

## Settled (Warren, 2026-12-01)

All five as recommended ("as your recommendations go please"):

1. No JSON in `as-serve`: it keeps who, the list, presence's bookkeeping and the words; each tool
   parses `who` and writes its messages.
2. One list, an entry that parses as an IP address an address, matched exactly, anything else a
   name; the key it goes by stays the tool's.
3. The folder watch looks on the tick.
4. A second `who` on one connection is refused.
5. `speaks` in `who`, and the server holds a client outside its versions to watching; a `who`
   without `speaks` is refused.

**s1 to s4 built 2026-12-01**, in `crates/serve` (`who.rs`, `people.rs`, `kit.rs`,
`watch.rs`), with the golden transcripts on the fixture in `src/contract.rs` and
`testdata/contract/`. Where the code differs from the sketches above:

- `when(at, now)` takes two `as_localtime::Local`s, and `stale` takes its words, so a tool that
  keeps its own times passes them as it has them.
- `May::anyone()` makes an empty list; `is_anyone()` asks. `allows(who, from)` is the check.
- `People::join_from(id, from)` beside `join`, for tests; `who_of`, `from`, `may_list`,
  `versions`, `get`, `len` beside the rest. `who` takes `speaks` as an `Option`, refusing None.
- The kit's client reads with `read`, not `next`.
- `Watch` sees a file by its size, modified time and inode, so a rename over it is a change.

Next: callboard takes it, at its next protocol change. Before that, the family's session has the
text below to do.

## For the family's session

Left by the suite session of 2026-12-01, which may change only the suite and `HANDOFFS.md`'s
line. Each is text; no code waits on it.

1. **`ServeContract.md`'s last paragraph** still says the RFC is to be written. It becomes a
   pointer: written and built, the RFC here, the state in `HANDOFFS.md`'s line.
2. **`CLAUDE.md`'s opening paragraph** says `ServeContract.md` is "for an RFC beside `as-serve`".
   It can say the RFC is `suite-audio-libs/RFC-serve-contract.md`, settled and built 2026-12-01.
3. **The bookmark in `NOTES.md`** doesn't name the contract. If callboard taking it is next,
   the bookmark points at callboard.
4. **Each tool's `docs/dev/TODO.md`**, or a handoff each tool's session will read: take the
   contract at its next protocol change, from this RFC and `CHANGES.md`'s 2026-12-01 entry,
   moving its pin to the suite's `6c35a5a` or later:
   - **callboard** (first): `oldest` in `server`, `speaks` in `who`, `presence`, `People` for its
     `peers`, a second `who` refused (it takes one over the first today), the kit's transcripts
     in its `page_protocol`.
   - **debi:** `who` once a connection in place of `by` on `open` (its team's names find a
     member as `by` does now), who and when in its stale words in place of "by someone else",
     `oldest`, `People`.
   - **folio:** `who` and the list, versions on cells and on its structure (5), its own undo in
     place of the shared one (6), the folder watch (`Watch`), parts (8).
   - **vkro:** `who` beside its controllers' addresses, at its next protocol change; its address
     check moves onto `May` and `People`.
5. **`STYLE.md`**: what a watcher's panel shows (`watching` in the status line), and how a stale
   refusal is drawn (the change kept, both shown). The brief's step 8.
6. **folio, debi and callboard each have an uncommitted `Cargo.lock`**: the family check built
   them against this folder, where `as-serve` now takes `as-localtime`. Their pins haven't moved.
   Each tool's next session keeps it with its pin bump, or `git checkout Cargo.lock` sets it back.

## Amended 2026-12-13 (Warren)

From the family's survey of the contract against what each tool does
(`../dexter-family/SURVEY-2026-12-13.md`):

- A tool one person works at takes no `oldest`, and no `who` with `speaks`. Its server and panel
  are on one machine, and the panel checking `version` itself (9's last sentence) is enough.
- jackbay and sonorack are wanted from another machine, so they take 1 to 3 and 9. Their
  controls are live, the last one winning: declared never stale (4).
- Dexter's `--controller` stands for 3 until its server moves onto `web-serve`.

No crate changes.
