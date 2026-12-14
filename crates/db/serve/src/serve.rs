//! The server: debi's [`web_serve::Tool`], holding each database's [`Store`] for as long as it
//! runs, so it's the only writer. It holds the servers' contract
//! (`RFC-serve-contract.md`; debi's choices in it are in
//! `docs/page-protocol.md`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use core_time::Local;
use db_core::db::{Change, Files, Refusal};
use db_core::{Config, Database, Id, Person, Push, Schema, Table, View, template};
use db_store::{KeepError, Reread, Store, host};
use serde_json::{Value, json};
use web_serve::{
    By, Clients, Id as ClientId, Joining, May, People, Request, Server, Tool, Versions, Watch, Who,
};

use crate::{OLDEST, PORT, SERVE_FILE, VERSION, wire};

/// A minute after the last change, a database that pushes by itself pushes.
const PUSH_AFTER: Duration = Duration::from_secs(60);
/// The `note` on what's sent because the files changed under the server.
const ON_DISK: &str = "changed on disk";

pub struct Debi {
    folder: PathBuf,
    clients: Clients,
    state: Mutex<State>,
    /// What to say on stderr; tests keep quiet.
    quiet: bool,
    /// How long after the last change a database that pushes by itself pushes, in ms.
    push_after: AtomicU64,
    /// The time, for a test that needs it still; none, the machine's.
    clock: Mutex<Option<SystemTime>>,
}

struct State {
    dbs: BTreeMap<String, Slot>,
    /// Who each client is, whether it may change anything, and what it has open. The suite's
    /// list is anyone: debi's is each database's team ([`Debi::author`]).
    people: People<Mine>,
    /// Imports in parts, by client, database and table: the rows so far.
    imports: HashMap<(ClientId, String, String), Table>,
    /// Who last changed each thing since the server started, and when, by database and thing
    /// (`people 3hw9fz2c`, `the view actors`): for a stale refusal's words.
    changed: HashMap<(String, String), Last>,
    /// Each database's folder, watched for changes made under the server.
    watches: BTreeMap<String, Watched>,
}

enum Slot {
    Open(Box<Open>),
    /// Its files don't fit, or it couldn't be opened: why.
    Closed(String),
}

struct Open {
    store: Store,
    push_due: Option<Instant>,
    /// The last push or pull, in words.
    said: String,
}

impl Open {
    fn slot(store: Store) -> Slot {
        Slot::Open(Box::new(Open { store, push_due: None, said: String::new() }))
    }
}

#[derive(Default)]
struct Mine {
    open: BTreeSet<String>,
    /// The record it's on: its database, table and id.
    editing: Option<(String, String, Id)>,
}

struct Last {
    /// None: found on disk.
    by: Option<Who>,
    at: SystemTime,
}

struct Watched {
    watch: Watch,
    /// Something changed, and hasn't been read yet.
    pending: bool,
}

/// A change refused because what it began from isn't what's there: the words, the thing as it
/// is now (null when it's gone), and which it is.
struct Stale {
    text: String,
    now: Value,
    which: Value,
}

/// A running server.
pub struct Running {
    pub server: Server<Debi>,
    pub debi: Arc<Debi>,
    pub addr: SocketAddr,
    pub thread: JoinHandle<io::Result<()>>,
}

impl Running {
    /// Stops it, closing every client, and takes the serve files away.
    pub fn stop(self) {
        self.server.stop();
        let _ = self.thread.join();
        self.debi.forget_serve_files();
    }
}

/// `debi serve`: every database named in `folder` (all of them when none are), opened and
/// put right, pulled if they have a remote, served on `addr`.
pub fn start(folder: &Path, names: &[String], addr: &str, quiet: bool) -> Result<Running, String> {
    let clients = Clients::new();
    let debi = load(folder, names, clients.clone(), quiet)?;
    let l = web_http::listen(addr).map_err(|e| format!("{addr}: {e}"))?;
    let bound = l.local_addr().map_err(|e| e.to_string())?;
    debi.write_serve_files(bound);
    let server = Server::new(debi.clone(), clients);
    let srv = server.clone();
    let thread = std::thread::spawn(move || srv.serve(l, 1));
    Ok(Running { server, debi, addr: bound, thread })
}

/// The databases opened as [`start`] opens them, sending to `clients`, and listening nowhere
/// yet.
pub fn load(folder: &Path, names: &[String], clients: Clients, quiet: bool) -> Result<Arc<Debi>, String> {
    let names: Vec<String> = if names.is_empty() {
        let mut n: Vec<String> = fs::read_dir(folder)
            .map(|rd| {
                rd.filter_map(Result::ok)
                    .filter(|e| e.path().join("debi.toml").exists())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        n.sort();
        n
    } else {
        names.to_vec()
    };
    let say = |m: &str| {
        if !quiet {
            eprintln!("debi serve: {m}");
        }
    };
    let mut st = State {
        dbs: BTreeMap::new(),
        people: People::new(May::anyone(), Versions { version: VERSION, oldest: OLDEST }),
        imports: HashMap::new(),
        changed: HashMap::new(),
        watches: BTreeMap::new(),
    };
    for n in &names {
        // Watched from before it's opened, so nothing changed in between is missed.
        st.watch(folder, n);
        let slot = match Store::open(&folder.join(n)) {
            Ok(mut s) => {
                for f in &s.found {
                    say(&format!("{n}: {f}"));
                }
                let mut said = String::new();
                if s.remote().is_some() {
                    said = match s.pull() {
                        Ok(r) => r,
                        Err(e) => format!("not pulled at start: {e}"),
                    };
                    say(&format!("{n}: {said}"));
                }
                Slot::Open(Box::new(Open { store: s, push_due: None, said }))
            }
            Err(e) => {
                say(&format!("{n}: closed: {e}"));
                Slot::Closed(e.to_string())
            }
        };
        st.dbs.insert(n.clone(), slot);
    }
    Ok(Arc::new(Debi {
        folder: folder.into(),
        clients,
        state: Mutex::new(st),
        quiet,
        push_after: AtomicU64::new(PUSH_AFTER.as_millis() as u64),
        clock: Mutex::new(None),
    }))
}

impl State {
    fn watch(&mut self, folder: &Path, db: &str) {
        if let Ok(watch) = Watch::new(&folder.join(db), &[".git", ".debi"]) {
            self.watches.insert(db.into(), Watched { watch, pending: false });
        }
    }

    /// Every client with `db` open, by number.
    fn with_open(&self, db: &str) -> Vec<ClientId> {
        self.people.iter().filter(|(_, m)| m.open.contains(db)).map(|(i, _)| i).collect()
    }
}

/// The address a client on this machine reaches it by.
fn reach(a: SocketAddr) -> String {
    if a.ip().is_unspecified() { format!("127.0.0.1:{}", a.port()) } else { a.to_string() }
}

impl Debi {
    /// How long after the last change a database that pushes by itself waits: a minute, unless
    /// a test wants it sooner.
    pub fn set_push_after(&self, d: Duration) {
        self.push_after.store(d.as_millis() as u64, Ordering::Relaxed);
    }

    /// The time stood still at `at`, for a test.
    pub fn set_clock(&self, at: SystemTime) {
        *self.clock.lock().unwrap_or_else(|e| e.into_inner()) = Some(at);
    }

    fn now(&self) -> SystemTime {
        self.clock.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_else(SystemTime::now)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn write_serve_files(&self, a: SocketAddr) {
        let st = self.lock();
        let at = format!("{}\n", reach(a));
        for (n, s) in &st.dbs {
            if let Slot::Open(_) = s {
                let _ = core_keep::save(self.folder.join(n).join(SERVE_FILE), at.as_bytes());
            }
        }
        let _ = core_keep::save(self.folder.join(".debi-serve"), at.as_bytes());
    }

    fn forget_serve_files(&self) {
        let st = self.lock();
        for n in st.dbs.keys() {
            let _ = fs::remove_file(self.folder.join(n).join(SERVE_FILE));
        }
        let _ = fs::remove_file(self.folder.join(".debi-serve"));
    }

    /// What every client is told first: the server and its databases; `you`, the client's own
    /// number, only on connecting; `note`, why it's sent unasked.
    fn server_msg(&self, st: &State, you: Option<ClientId>, note: Option<&str>) -> String {
        let dbs: Vec<Value> = st
            .dbs
            .iter()
            .map(|(n, s)| match s {
                Slot::Open(o) => {
                    let d = o.store.db();
                    json!({
                        "name": n,
                        "home": d.config.home,
                        "readOnly": o.store.unwritable(),
                        "closed": null,
                        "tables": d.tables.len(),
                    })
                }
                Slot::Closed(why) => {
                    json!({"name": n, "home": null, "readOnly": null, "closed": why, "tables": 0})
                }
            })
            .collect();
        wire(json!({
            "type": "server",
            "version": VERSION,
            "oldest": OLDEST,
            "build": env!("CARGO_PKG_VERSION"),
            "host": host(),
            "databases": dbs,
            "you": you,
            "note": note,
        }))
    }

    /// Sends `text` to every client with `db` open.
    fn to_db(&self, st: &State, db: &str, text: &str) {
        for i in st.with_open(db) {
            self.clients.send_to(i, text);
        }
    }

    fn presence(&self, st: &State, db: &str) {
        let team = match st.dbs.get(db) {
            Some(Slot::Open(o)) => Some(&o.store.db().config),
            _ => None,
        };
        let clients: Vec<Value> = st
            .people
            .present()
            .filter_map(|p| {
                let mine = st.people.get(p.client).filter(|m| m.open.contains(db))?;
                let editing = match &mine.editing {
                    Some((d, t, id)) if d == db => json!({"table": t, "id": id.to_string()}),
                    _ => Value::Null,
                };
                let name = p.who.zip(team).and_then(|(w, c)| c.person(&w.user).ok()).map(|x| x.name.clone());
                Some(json!({
                    "client": p.client,
                    "user": p.who.map(|w| &w.user),
                    "host": p.who.map(|w| &w.host),
                    "from": p.from,
                    "name": name,
                    "editing": editing,
                }))
            })
            .collect();
        self.to_db(st, db, &wire(json!({"type": "presence", "db": db, "clients": clients})));
    }

    /// The remote's state, to everyone with `db` open, or to `only` one.
    fn remote_to(&self, st: &State, db: &str, only: Option<ClientId>) {
        let Some(Slot::Open(o)) = st.dbs.get(db) else { return };
        let s = &o.store;
        let push = match s.db().config.push {
            Push::Asked => "asked",
            Push::Auto => "auto",
        };
        let m = wire(json!({
            "type": "remote",
            "db": db,
            "url": s.remote(),
            "push": push,
            "unpushed": s.unpushed(),
            "said": o.said,
        }));
        match only {
            Some(c) => self.clients.send_to(c, &m),
            None => self.to_db(st, db, &m),
        }
    }

    fn remote_msg(&self, st: &State, db: &str) {
        self.remote_to(st, db, None);
    }

    /// The files that differ between two states of a database: their text, or null for one
    /// that's gone.
    fn files_msg(db: &str, head: &str, before: Option<&Files>, after: &Files, note: Option<&str>) -> String {
        let mut f = serde_json::Map::new();
        for (p, t) in after {
            if before.and_then(|b| b.get(p)) != Some(t) {
                f.insert(p.clone(), json!(t));
            }
        }
        if let Some(b) = before {
            for p in b.keys().filter(|p| !after.contains_key(*p)) {
                f.insert(p.clone(), Value::Null);
            }
        }
        wire(json!({
            "type": "files", "db": db, "head": head, "whole": before.is_none(), "files": f, "note": note,
        }))
    }

    fn done(&self, to: ClientId, text: &str, id: Option<Id>, notes: &[String]) {
        let m = json!({"type": "done", "text": text, "id": id.map(|i| i.to_string()), "notes": notes});
        self.clients.send_to(to, &wire(m));
    }

    fn refuse_stale(&self, to: ClientId, s: Stale) {
        let mut m = json!({"type": "refused", "text": s.text, "now": s.now});
        for (k, v) in s.which.as_object().into_iter().flatten() {
            m[k] = v.clone();
        }
        self.clients.send_to(to, &wire(m));
    }

    /// The database a command names, open, for a client that has it open.
    fn opened<'a>(st: &'a mut State, from: ClientId, db: &str) -> Result<&'a mut Open, String> {
        if !st.people.get(from).is_some_and(|m| m.open.contains(db)) {
            return Err(format!("{db} isn't open here: open it first"));
        }
        match st.dbs.get_mut(db) {
            Some(Slot::Open(o)) => Ok(o),
            Some(Slot::Closed(why)) => Err(format!("{db} is closed: {why}")),
            None => Err(format!("no database {db}")),
        }
    }

    /// Whether a client may change `db`, and who its commits are by; or why it watches. The
    /// list is the database's team, found by the user it said it is. With no team, anyone who
    /// has said who they are, committed as `user <user@host>`.
    fn author(st: &State, from: ClientId, db: &str) -> Result<Person, String> {
        let who = st.people.may_change(from)?;
        let Some(Slot::Open(o)) = st.dbs.get(db) else { return Err(format!("no database {db}")) };
        let team = &o.store.db().config;
        if team.team.is_empty() {
            return Ok(unlisted(who));
        }
        match team.matching(&who.user).as_slice() {
            [p] => Ok((*p).clone()),
            [] => Err(format!("{} isn't on the team, so watches: {}", who.user, team.names())),
            _ => Err(format!("more than one {} on the team, so watches: say the whole name", who.user)),
        }
    }

    /// Something written, or found: each thing that changed noted with who and when, the files
    /// that changed sent to everyone with it open, the remote's state, and a push in a minute if
    /// it pushes by itself. `by` is none for what was found on disk.
    fn after_write(&self, st: &mut State, db: &str, before: &Database, by: Option<&Who>, note: Option<&str>) {
        let at = self.now();
        let Some(Slot::Open(o)) = st.dbs.get_mut(db) else { return };
        let now = o.store.db();
        for thing in changes(before, now) {
            st.changed.insert((db.into(), thing), Last { by: by.cloned(), at });
        }
        let (old, new) = (before.files(), now.files());
        if now.config.push == Push::Auto && o.store.remote().is_some() {
            o.push_due =
                Some(Instant::now() + Duration::from_millis(self.push_after.load(Ordering::Relaxed)));
        }
        if old != new {
            let m = Self::files_msg(db, &o.store.head(), Some(&old), &new, note);
            self.to_db(st, db, &m);
        }
        self.remote_msg(st, db);
    }

    /// A database's files read again, since they may have changed under the server (the
    /// contract's 11), and what changed sent unasked. False when the disk or git failed, so
    /// it's to be tried again.
    fn refresh(&self, st: &mut State, db: &str) -> bool {
        let Some(Slot::Open(o)) = st.dbs.get_mut(db) else { return true };
        let (before, could) = (o.store.db().clone(), o.store.unwritable());
        let found = o.store.reread();
        let can = o.store.unwritable();
        match found {
            Ok(Reread::Same) => true,
            Ok(Reread::Took) => {
                self.note(&format!("{db}: {ON_DISK}"));
                let now = match st.dbs.get(db) {
                    Some(Slot::Open(o)) => o.store.db().clone(),
                    _ => return true,
                };
                // The team or the remote's way may have changed with the files.
                let told = now.files() != before.files() || can != could;
                if told {
                    self.after_write(st, db, &before, None, Some(ON_DISK));
                    let m = self.server_msg(st, None, Some(&format!("{db}: {ON_DISK}")));
                    self.clients.send(&m);
                    self.presence(st, db);
                }
                true
            }
            Ok(Reread::Misfit(why)) => {
                self.note(&format!("{db}: {ON_DISK}, and doesn't fit: {why}"));
                let m = self.server_msg(st, None, Some(&format!("{db}: {ON_DISK}")));
                self.clients.send(&m);
                true
            }
            Err(e) => {
                self.note(&format!("{db}: {ON_DISK}, and not read yet: {e}"));
                false
            }
        }
    }

    /// A database opened again from its folder: after a keep that failed on the disk or in git,
    /// so what's on disk is what's served, or a closed one whose files have changed. Everyone
    /// with it open is sent it whole.
    fn reopen(&self, st: &mut State, db: &str, note: Option<&str>) {
        // The old store is dropped first, so its lock is let go.
        let was = match st.dbs.remove(db) {
            Some(Slot::Closed(why)) => Some(why),
            _ => None,
        };
        let slot = match Store::open(&self.folder.join(db)) {
            Ok(s) => Open::slot(s),
            Err(e) => Slot::Closed(e.to_string()),
        };
        let same = matches!(&slot, Slot::Closed(why) if was.as_ref() == Some(why));
        st.dbs.insert(db.into(), slot);
        if let Some(Slot::Open(o)) = st.dbs.get(db) {
            // Found by the command line here, if it wasn't open when the server started.
            if let Ok(at) = fs::read_to_string(self.folder.join(".debi-serve")) {
                let _ = core_keep::save(self.folder.join(db).join(SERVE_FILE), at.as_bytes());
            }
            let m = Self::files_msg(db, &o.store.head(), None, &o.store.db().files(), note);
            self.to_db(st, db, &m);
        }
        if !same {
            let m = self.server_msg(st, None, note.map(|n| format!("{db}: {n}")).as_deref());
            self.clients.send(&m);
        }
    }

    /// A stale refusal's words for `thing` of `db` (the contract's 4): who changed it and when,
    /// as the server saw it, or as history has it from before the server started.
    fn stale(
        &self,
        st: &State,
        db: &str,
        thing: &str,
        verb: &str,
        history: impl FnOnce(&Store) -> Option<(SystemTime, String)>,
    ) -> String {
        let now = Local::at(self.now());
        let when = |at: SystemTime| web_serve::when(Local::at(at), now);
        if let Some(l) = st.changed.get(&(db.to_string(), thing.to_string())) {
            let by = l.by.as_ref().map_or(By::Disk, By::Client);
            return web_serve::stale(thing, by, &when(l.at), verb);
        }
        match st.dbs.get(db) {
            Some(Slot::Open(o)) => match history(&o.store) {
                // History has a name and no machine.
                Some((at, who)) => format!(
                    "{thing} changed since you began, by {who} at {}: look at it again, then {verb}",
                    when(at)
                ),
                None => web_serve::stale(thing, By::Disk, &when(self.now()), verb),
            },
            _ => web_serve::stale(thing, By::Disk, &when(self.now()), verb),
        }
    }

    /// The revision rule for a record: a change that rewrites or removes it names the version it
    /// began from. Ok(None) to go on, to the keep's own checks.
    fn record_stale(
        &self,
        st: &State,
        db: &str,
        table: &str,
        id: &Id,
        from: Option<&str>,
        cmd: &str,
    ) -> Result<Option<Stale>, String> {
        let Some(Slot::Open(o)) = st.dbs.get(db) else { return Ok(None) };
        let Ok(t) = o.store.db().table(table) else { return Ok(None) };
        let version = t.version(id);
        let thing = format!("{table} {id}");
        match (&version, from) {
            (Some(v), Some(f)) if v == f => return Ok(None),
            (Some(_), None) => return Err(format!("{cmd} needs from: the version you began from")),
            // Gone, and not since the server started: the keep says there's no such record.
            (None, from) if from.is_none() || !st.changed.contains_key(&(db.into(), thing.clone())) => {
                return Ok(None);
            }
            _ => {}
        }
        let now = match &version {
            Some(v) => {
                let fields: serde_json::Map<String, Value> = t
                    .schema
                    .fields
                    .iter()
                    .map(|f| {
                        (f.name.clone(), json!(t.get(id, &f.name).map(|v| v.text()).unwrap_or_default()))
                    })
                    .collect();
                json!({"version": v, "fields": fields})
            }
            None => Value::Null,
        };
        let verb = if cmd == "remove" { "remove" } else { "keep" };
        let text = self.stale(st, db, &thing, verb, |s| s.last_change(table, id));
        Ok(Some(Stale { text, now, which: json!({"db": db, "table": table, "id": id.to_string()}) }))
    }

    /// The revision rule for a view: saving over one names the version it began from.
    fn view_stale(&self, st: &State, db: &str, name: &str, from: Option<&str>) -> Option<Stale> {
        let Some(Slot::Open(o)) = st.dbs.get(db) else { return None };
        let there = o.store.db().views.get(name);
        let now = there.map_or(Value::Null, |v| json!({"version": v.version(), "view": v.write()}));
        let which = json!({"db": db, "view": name});
        let text = match (there.map(View::version), from) {
            (None, None) => return None,
            (Some(v), Some(f)) if v == f => return None,
            (Some(_), None) => {
                format!(
                    "there's a view {name} already: to save over it, view needs from, the version you began from"
                )
            }
            _ => self.stale(st, db, &format!("the view {name}"), "keep", |s| s.view_change(name)),
        };
        Some(Stale { text, now, which })
    }

    fn keep(
        &self,
        st: &mut State,
        from: ClientId,
        db: &str,
        ch: &Change,
        began: Option<&str>,
    ) -> Result<(), String> {
        Self::opened(st, from, db)?;
        let author = Self::author(st, from, db)?;
        let stale = match ch {
            Change::Set { table, id, .. } => self.record_stale(st, db, table, id, began, "set")?,
            Change::Remove { table, id } => self.record_stale(st, db, table, id, began, "remove")?,
            _ => None,
        };
        if let Some(s) = stale {
            self.refuse_stale(from, s);
            return Ok(());
        }
        let who = st.people.who_of(from).cloned();
        let o = Self::opened(st, from, db)?;
        let before = o.store.db().clone();
        match o.store.keep(ch, Some(&author)) {
            Ok(k) => {
                self.after_write(st, db, &before, who.as_ref(), None);
                self.done(from, &k.message, Some(k.id), &k.notes);
                Ok(())
            }
            Err(e @ KeepError::Failed(_)) => {
                self.reopen(st, db, None);
                Err(e.to_string())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// Any other write, by a function of the store: its words back, or why not.
    fn write(
        &self,
        st: &mut State,
        from: ClientId,
        db: &str,
        f: impl FnOnce(&mut Store, &Person) -> Result<String, KeepError>,
    ) -> Result<(), String> {
        Self::opened(st, from, db)?;
        let author = Self::author(st, from, db)?;
        let who = st.people.who_of(from).cloned();
        let o = Self::opened(st, from, db)?;
        let before = o.store.db().clone();
        match f(&mut o.store, &author) {
            Ok(said) => {
                self.after_write(st, db, &before, who.as_ref(), None);
                self.done(from, &said, None, &[]);
                Ok(())
            }
            Err(e @ KeepError::Failed(_)) => {
                self.reopen(st, db, None);
                Err(e.to_string())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn run(&self, from: ClientId, v: &Value) -> Result<(), String> {
        let cmd = v.get("cmd").and_then(Value::as_str).ok_or("that isn't a command")?;
        let s = |k: &str| v.get(k).and_then(Value::as_str);
        let need = |k: &str| s(k).ok_or_else(|| format!("{cmd} needs {k}"));
        let mut st = self.lock();
        let st = &mut *st;
        // Whatever changed on disk is read first, so nothing is answered or written over it.
        if cmd != "new"
            && let Some(db) = s("db")
        {
            self.refresh(st, db);
        }
        match cmd {
            "who" => {
                let who = Who::new(need("user")?, need("host")?)?;
                let speaks =
                    v.get("speaks").and_then(Value::as_u64).map(|n| u32::try_from(n).unwrap_or(u32::MAX));
                let watch = v.get("watch").and_then(Value::as_bool) == Some(true);
                let said = st.people.who(from, who, speaks, watch)?;
                let open: Vec<String> =
                    st.people.get(from).map(|m| m.open.iter().cloned().collect()).unwrap_or_default();
                for db in open {
                    self.presence(st, &db);
                }
                self.done(from, &said, None, &[]);
                Ok(())
            }
            "open" => {
                let db = need("db")?;
                let o = match st.dbs.get(db) {
                    Some(Slot::Open(o)) => o,
                    Some(Slot::Closed(why)) => return Err(format!("{db} is closed: {why}")),
                    None => return Err(format!("no database {db} here")),
                };
                let files = Self::files_msg(db, &o.store.head(), None, &o.store.db().files(), None);
                st.people.get_mut(from).ok_or("not admitted")?.open.insert(db.into());
                self.clients.send_to(from, &files);
                self.remote_to(st, db, Some(from));
                self.presence(st, db);
                // A client that has said who it is, and watches here, is told why now.
                let said = match st.people.who_of(from).map(|_| Self::author(st, from, db)) {
                    Some(Err(why)) => format!("{db} open, watching: {why}"),
                    _ => format!("{db} open"),
                };
                self.done(from, &said, None, &[]);
                Ok(())
            }
            "close" => {
                let db = need("db")?;
                let m = st.people.get_mut(from).ok_or("not admitted")?;
                if !m.open.remove(db) {
                    return Err(format!("{db} isn't open here"));
                }
                if m.editing.as_ref().is_some_and(|e| e.0 == db) {
                    m.editing = None;
                }
                self.presence(st, db);
                self.done(from, &format!("{db} closed"), None, &[]);
                Ok(())
            }
            "editing" => {
                let db = need("db")?;
                let o = Self::opened(st, from, db)?;
                let rec = match (s("table"), s("id")) {
                    (Some(t), Some(i)) => {
                        let id = Id::parse(i)?;
                        if !o.store.db().table(t)?.rows.contains_key(&id) {
                            return Err(format!("{t} has no record {id}"));
                        }
                        Some((db.to_string(), t.to_string(), id))
                    }
                    (None, None) => None,
                    _ => return Err("editing needs a table and an id, or neither to stop".into()),
                };
                let m = st.people.get_mut(from).ok_or("not admitted")?;
                if m.editing != rec {
                    m.editing = rec;
                    self.presence(st, db);
                }
                Ok(())
            }
            "add" => {
                let ch =
                    Change::Add { table: need("table")?.into(), edits: edits(v, cmd)?, items: items(v)? };
                self.keep(st, from, need("db")?, &ch, None)
            }
            "set" => {
                let ch = Change::Set {
                    table: need("table")?.into(),
                    id: Id::parse(need("id")?)?,
                    edits: edits(v, cmd)?,
                    // Checked here, with who and when (`record_stale`).
                    from: None,
                };
                self.keep(st, from, need("db")?, &ch, s("from"))
            }
            "remove" => {
                let ch = Change::Remove { table: need("table")?.into(), id: Id::parse(need("id")?)? };
                self.keep(st, from, need("db")?, &ch, s("from"))
            }
            "restore" => {
                let db = need("db")?;
                let (table, id) = (need("table")?, Id::parse(need("id")?)?);
                let records = Self::opened(st, from, db)?.store.removed(table, &id)?;
                self.keep(st, from, db, &Change::Restore { records }, None)
            }
            "import" => {
                let (db, table) = (need("db")?, need("table")?);
                Self::opened(st, from, db)?;
                Self::author(st, from, db)?;
                let schema = Schema::parse(need("schema")?).map_err(|e| format!("the schema: {e}"))?;
                let part =
                    Table::read(table, schema.clone(), need("csv")?).map_err(|m| format!("the rows: {m}"))?;
                let key = (from, db.to_string(), table.to_string());
                let so_far =
                    st.imports.entry(key.clone()).or_insert_with(|| Table::new(table, schema.clone()));
                if so_far.schema != schema {
                    st.imports.remove(&key);
                    return Err("a part of the import came with another schema".into());
                }
                for (id, r) in part.rows {
                    if so_far.rows.insert(id, r).is_some() {
                        st.imports.remove(&key);
                        return Err(format!("{id} is in the import twice"));
                    }
                }
                if v.get("more").and_then(Value::as_bool) == Some(true) {
                    return Ok(());
                }
                let t = st.imports.remove(&key).unwrap();
                self.write(st, from, db, |s, who| s.add_table(t, Some(who)))
            }
            "view" => {
                let (db, name) = (need("db")?, need("name")?.to_string());
                let view = View::parse(need("view")?)?;
                Self::opened(st, from, db)?;
                Self::author(st, from, db)?;
                if let Some(stale) = self.view_stale(st, db, &name, s("from")) {
                    self.refuse_stale(from, stale);
                    return Ok(());
                }
                self.write(st, from, db, |s, who| s.save_view(&name, view, Some(who)))
            }
            "team" => {
                let db = need("db")?;
                let (name, email) = (need("name")?.to_string(), need("email")?.to_string());
                let me = st.people.who_of(from).cloned();
                self.write(st, from, db, |s, who| {
                    let mut c = s.db().config.clone();
                    c.team.push(Person { name: name.clone(), email });
                    let c = Config::parse(&c.write()).map_err(|e| KeepError::Refused(problem(e)))?;
                    let out = me.filter(|w| c.matching(&w.user).len() != 1);
                    s.set_config(c, &format!("debi: {name} joins the team"), Some(who))?;
                    Ok(match out {
                        // The first name on a team may not be the one who put it there.
                        Some(w) => format!("{name} is on the team; {} isn't, so watches from here", w.user),
                        None => format!("{name} is on the team"),
                    })
                })
            }
            "remote" => {
                let (db, url) = (need("db")?, need("url")?.to_string());
                let push = match s("push").unwrap_or("asked") {
                    "asked" => Push::Asked,
                    "auto" => Push::Auto,
                    o => return Err(format!("{o}? push is asked or auto")),
                };
                self.write(st, from, db, |s, who| s.set_remote(&url, push, Some(who)))
            }
            "push" => {
                let db = need("db")?;
                Self::opened(st, from, db)?;
                Self::author(st, from, db)?;
                let o = Self::opened(st, from, db)?;
                if o.store.remote().is_none() {
                    return Err("no remote yet: debi remote DB URL adds one".into());
                }
                let r = o.store.push();
                o.said = r.clone().unwrap_or_else(|e| e.clone());
                o.push_due = None;
                self.remote_msg(st, db);
                let said = r?;
                self.done(from, &said, None, &[]);
                Ok(())
            }
            "pull" => {
                let db = need("db")?;
                Self::opened(st, from, db)?;
                Self::author(st, from, db)?;
                let o = Self::opened(st, from, db)?;
                if o.store.remote().is_none() {
                    return Err("no remote yet: debi remote DB URL adds one".into());
                }
                let (before, could) = (o.store.db().clone(), o.store.unwritable());
                let r = o.store.pull();
                o.said = r.clone().unwrap_or_else(|e| e.clone());
                let moved = o.store.unwritable() != could;
                // What a pull brings is nobody's here: a stale refusal says it came on disk.
                self.after_write(st, db, &before, None, None);
                if moved {
                    let m = self.server_msg(st, None, Some(&format!("{db}: {ON_DISK}")));
                    self.clients.send(&m);
                }
                let said = r?;
                self.done(from, &said, None, &[]);
                Ok(())
            }
            "log" => {
                let db = need("db")?;
                let o = Self::opened(st, from, db)?;
                let id = s("id").map(Id::parse).transpose()?;
                let most = v.get("most").and_then(Value::as_u64).unwrap_or(50).min(1000) as usize;
                let entries: Vec<Value> = o
                    .store
                    .log(s("table"), id.as_ref(), most)?
                    .into_iter()
                    .map(|e| json!({"commit": e.commit, "when": e.when, "who": e.who, "message": e.message}))
                    .collect();
                self.clients.send_to(from, &wire(json!({"type": "log", "db": db, "entries": entries})));
                Ok(())
            }
            "new" => {
                // No database yet, so no team: anyone who has said who they are.
                let author = unlisted(st.people.may_change(from)?);
                let db = need("db")?;
                db_core::text::check_name("database", db)?;
                if st.dbs.contains_key(db) {
                    return Err(format!("there's a {db} already"));
                }
                let from_t = s("from").unwrap_or("contacts");
                let d = template::make(from_t, db, &host())?;
                let store =
                    Store::create(&self.folder.join(db), &d, Some(&author)).map_err(|e| e.to_string())?;
                st.dbs.insert(db.into(), Open::slot(store));
                let at = fs::read_to_string(self.folder.join(".debi-serve")).unwrap_or_default();
                let _ = core_keep::save(self.folder.join(db).join(SERVE_FILE), at.as_bytes());
                st.watch(&self.folder, db);
                self.clients.send(&self.server_msg(st, None, None));
                self.done(from, &format!("made {db} from {from_t}"), None, &[]);
                Ok(())
            }
            other => Err(format!("{other}? isn't a command")),
        }
    }
}

/// A commit's author for someone on no list: their user, at their machine.
fn unlisted(w: &Who) -> Person {
    Person { name: w.user.clone(), email: w.to_string() }
}

/// The things that differ between two states of a database, as a stale refusal names them:
/// records (`people 3hw9fz2c`) and views (`the view actors`).
fn changes(before: &Database, after: &Database) -> Vec<String> {
    let mut out = Vec::new();
    let tables: BTreeSet<&String> = before.tables.keys().chain(after.tables.keys()).collect();
    for n in tables {
        let (a, b) = (before.tables.get(n), after.tables.get(n));
        let ids: BTreeSet<&Id> = a.iter().chain(b.iter()).flat_map(|t| t.rows.keys()).collect();
        for id in ids {
            if a.and_then(|t| t.version(id)) != b.and_then(|t| t.version(id)) {
                out.push(format!("{n} {id}"));
            }
        }
    }
    let views: BTreeSet<&String> = before.views.keys().chain(after.views.keys()).collect();
    for n in views {
        if before.views.get(n) != after.views.get(n) {
            out.push(format!("the view {n}"));
        }
    }
    out
}

fn problem(why: String) -> Refusal {
    Refusal::Problems(vec![db_core::Problem { field: None, why }])
}

/// A command's `fields`, an object of field to text as typed.
/// An add's line items, made with the record: each its table and fields, as `add`'s own.
fn items(v: &Value) -> Result<Vec<db_core::NewItem>, String> {
    let Some(a) = v.get("items") else { return Ok(vec![]) };
    let a = a.as_array().ok_or("items is a list, each a table and its fields")?;
    a.iter()
        .map(|i| {
            let table = i.get("table").and_then(Value::as_str).ok_or("each of items needs a table")?;
            Ok(db_core::NewItem { table: table.into(), edits: edits(i, "each of items")? })
        })
        .collect()
}

fn edits(v: &Value, cmd: &str) -> Result<Vec<db_core::Edit>, String> {
    let Some(f) = v.get("fields") else { return Err(format!("{cmd} needs fields")) };
    let f = f.as_object().ok_or("fields is an object, each field's text")?;
    f.iter()
        .map(|(k, t)| {
            let text = t.as_str().ok_or_else(|| format!("{k}: the text as typed, in quotes"))?;
            Ok(db_core::Edit { field: k.clone(), text: text.into() })
        })
        .collect()
}

impl Tool for Debi {
    fn hello(&self, joining: &mut Joining) {
        let mut st = self.lock();
        st.people.join(joining);
        let you = joining.id();
        joining.admit(vec![self.server_msg(&st, Some(you), None)]);
    }

    fn command(&self, from: ClientId, data: &[u8]) -> Result<(), String> {
        let v: Value = serde_json::from_slice(data).map_err(|_| "that isn't a command".to_string())?;
        self.run(from, &v)
    }

    fn refusal(&self, why: &str) -> String {
        wire(json!({"type": "refused", "text": why, "now": null}))
    }

    fn left(&self, id: ClientId) {
        let mut st = self.lock();
        st.imports.retain(|k, _| k.0 != id);
        let open = st.people.get(id).map(|m| m.open.clone()).unwrap_or_default();
        if st.people.left(id) {
            for db in &open {
                self.presence(&st, db);
            }
        }
    }

    fn tick(&self) {
        let mut st = self.lock();
        // Folders changed under the server, read once they've been still for a tick, so a file
        // half written isn't taken for the whole of it.
        let mut settled = Vec::new();
        for (n, w) in &mut st.watches {
            if !w.watch.look().is_empty() {
                w.pending = true;
            } else if w.pending {
                settled.push(n.clone());
            }
        }
        for n in settled {
            let read = match st.dbs.get(&n) {
                Some(Slot::Closed(_)) => {
                    self.reopen(&mut st, &n, Some(ON_DISK));
                    true
                }
                _ => self.refresh(&mut st, &n),
            };
            if let Some(w) = st.watches.get_mut(&n) {
                w.pending = !read;
            }
        }
        let due: Vec<String> = st
            .dbs
            .iter()
            .filter_map(|(n, s)| match s {
                Slot::Open(o) if o.push_due.is_some_and(|d| d <= Instant::now()) => Some(n.clone()),
                _ => None,
            })
            .collect();
        for n in due {
            if let Some(Slot::Open(o)) = st.dbs.get_mut(&n) {
                o.push_due = None;
                o.said = match o.store.push() {
                    Ok(s) => s,
                    Err(e) => format!("not pushed: {e}"),
                };
                let said = o.said.clone();
                self.note(&format!("{n}: {said}"));
            }
            self.remote_msg(&st, &n);
        }
    }

    fn get(&self, req: &Request, w: &mut TcpStream) -> bool {
        if req.path != "/" {
            return false;
        }
        let st = self.lock();
        let names: Vec<&str> = st.dbs.keys().map(String::as_str).collect();
        let body = format!("debi serve {}: {}\n", env!("CARGO_PKG_VERSION"), names.join(", "));
        web_http::respond(
            w,
            req.method == "HEAD",
            200,
            &[("Content-Type", "text/plain; charset=utf-8")],
            body.as_bytes(),
        );
        true
    }

    fn note(&self, msg: &str) {
        if !self.quiet {
            eprintln!("debi serve: {msg}");
        }
    }
}

/// The default address: this machine only, or the LAN.
pub fn default_addr(lan: bool) -> String {
    if lan { format!("0.0.0.0:{PORT}") } else { format!("127.0.0.1:{PORT}") }
}
