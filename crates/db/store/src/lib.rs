//! A debi database on disk: its folder, a git repository; the order a kept change is written
//! in; the recovery at start; history read back (`docs/plan.md`, "The order of writing").
//!
//! A kept change, in order: checked (the core), staged (each new file written whole in
//! `.debi/stage`, synced), journaled (`.debi/journal`, saying what's to come), renamed into
//! place, committed, the journal taken away, then applied to the engine. Killed between any two,
//! the next start finishes it or never began it: a journal means every staged file goes in and
//! is committed; no journal means the stage is thrown away.
//!
//! Moved from debi at `73fafdf13c15e1c53b9e5a3d9c4ab1826184cdb2` on 2026-12-14, when Warren
//! made debi's database engine the family's, so that till's work on it reaches debi. `debi.toml`,
//! `.debi/` and the names in messages are what's on disk and on the wire, and stay. The
//! `docs/plan.md` and `docs/files.md` its comments name are debi's.

mod git;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use db_core::db::{self, CONFIG, FileMisfit, Files, Old};
use db_core::{Change, Config, Database, Engine, Id, Kept, Person, Push, Refusal, Table, View, csv};
use journal::Journal;

pub use git::run as git;

/// Where debi keeps its own working files inside a database's folder, out of git.
pub const WORK: &str = ".debi";

/// This machine's host name: a database's home is named by it. `DEBI_HOST` stands in for it,
/// for tests whose files mustn't depend on the machine they run on.
pub fn host() -> String {
    if let Ok(h) = std::env::var("DEBI_HOST")
        && !h.trim().is_empty()
    {
        return h.trim().to_string();
    }
    for p in ["/proc/sys/kernel/hostname", "/etc/hostname"] {
        if let Ok(s) = fs::read_to_string(p)
            && !s.trim().is_empty()
        {
            return s.trim().to_string();
        }
    }
    "localhost".into()
}

/// A step of writing, for the tests that stop a keep between two of them as a kill would.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Every new file written to the stage.
    Staged,
    /// The journal written.
    Journaled,
    /// The nth file renamed into place, from 1.
    Renamed(usize),
    /// The commit made.
    Committed,
    /// The journal taken away.
    Cleared,
}

impl Step {
    /// `staged`, `journaled`, `renamed-1`, `committed`, `cleared`.
    pub fn parse(s: &str) -> Option<Step> {
        Some(match s {
            "staged" => Step::Staged,
            "journaled" => Step::Journaled,
            "committed" => Step::Committed,
            "cleared" => Step::Cleared,
            _ => Step::Renamed(s.strip_prefix("renamed-")?.parse().ok()?),
        })
    }
}

#[derive(Debug)]
pub enum KeepError {
    Refused(Refusal),
    /// The database's home is elsewhere, or it's open read only for another reason.
    ReadOnly(String),
    /// The disk or git failed. What's on disk is whole; the next start finishes or drops it.
    Failed(io::Error),
    /// Stopped at a step, for a test.
    Stopped(Step),
}

impl std::fmt::Display for KeepError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            KeepError::Refused(r) => write!(f, "not kept: {r}"),
            KeepError::ReadOnly(why) => write!(f, "not kept: {why}"),
            KeepError::Failed(e) => write!(f, "not kept, the disk or git failing: {e}"),
            KeepError::Stopped(s) => write!(f, "stopped at {s:?}, for a test"),
        }
    }
}

impl std::error::Error for KeepError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            KeepError::Refused(r) => Some(r),
            KeepError::Failed(e) => Some(e),
            KeepError::ReadOnly(_) | KeepError::Stopped(_) => None,
        }
    }
}

impl From<io::Error> for KeepError {
    fn from(e: io::Error) -> Self {
        KeepError::Failed(e)
    }
}

/// A failure that comes as words, as git's and the engine's do.
fn broke(e: String) -> KeepError {
    KeepError::Failed(io::Error::other(e))
}

#[derive(Debug)]
pub enum OpenError {
    /// Its files don't fit: each, and where.
    Misfits(Vec<FileMisfit>),
    /// The disk or git failed, or what's there can't be a database.
    Failed(io::Error),
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            OpenError::Misfits(m) => {
                writeln!(f, "it stays closed until these are put right:")?;
                for x in m {
                    writeln!(f, "  {x}")?;
                }
                Ok(())
            }
            OpenError::Failed(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for OpenError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            OpenError::Misfits(_) => None,
            OpenError::Failed(e) => Some(e),
        }
    }
}

/// The system's own error, kept as it is.
impl From<io::Error> for OpenError {
    fn from(e: io::Error) -> Self {
        OpenError::Failed(e)
    }
}

/// A failure that comes as words, as git's and the engine's do.
fn failed(e: impl Into<String>) -> OpenError {
    OpenError::Failed(io::Error::other(e.into()))
}

/// What reading a database's files again found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reread {
    /// As they were.
    Same,
    /// Changed, and they fit: taken, and committed as found unless the home is elsewhere.
    Took,
    /// Changed, and they don't fit: why. The database stays as it was, and isn't written to.
    Misfit(String),
}

/// A database open on disk.
pub struct Store {
    root: PathBuf,
    db: Database,
    engine: Engine,
    /// Why it's open read only, if it is.
    read_only: Option<String>,
    /// What the start found and put right.
    pub found: Vec<String>,
    /// For tests: a keep stops after this step, as if killed.
    pub stop_at: Option<Step>,
    /// debi's files as they were on disk when last read or written, byte for byte; none when
    /// they couldn't be read as text. Nothing is written over files that differ from these.
    disk: Option<Files>,
    /// Why the files on disk, changed since they were opened, don't fit.
    misfit: Option<String>,
    _lock: File,
}

/// The paths of a database's own files, the ones debi reads, writes and commits.
fn is_debis(p: &str) -> bool {
    p == CONFIG
        || ["tables/", "views/", "layouts/"].iter().any(|d| {
            p.strip_prefix(d)
                .is_some_and(|f| !f.contains('/') && (f.ends_with(".toml") || f.ends_with(".csv")))
        })
}

/// Every one of a database's own files, as text.
fn read_files(root: &Path) -> Result<Files, OpenError> {
    let mut files = Files::new();
    let cfg = root.join(CONFIG);
    if cfg.exists() {
        files.insert(CONFIG.into(), read_text(&cfg)?);
    }
    for d in ["tables", "views", "layouts"] {
        let dir = root.join(d);
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd {
            let e = e.map_err(OpenError::from)?;
            let name = e.file_name().to_string_lossy().into_owned();
            let rel = format!("{d}/{name}");
            if is_debis(&rel) && e.file_type().map_err(OpenError::from)?.is_file() {
                files.insert(rel, read_text(&e.path())?);
            }
        }
    }
    Ok(files)
}

fn read_text(p: &Path) -> Result<String, OpenError> {
    let b = fs::read(p).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", p.display())))?;
    String::from_utf8(b).map_err(|_| {
        OpenError::Misfits(vec![FileMisfit {
            file: p.file_name().unwrap().to_string_lossy().into(),
            misfit: db_core::table::Misfit::new("not UTF-8 text; debi keeps text only, never binary files"),
        }])
    })
}

/// Holds `.debi/lock` for as long as the store is open, so two debis never write one database
/// at once on this machine.
fn lock(root: &Path) -> Result<File, OpenError> {
    let work = root.join(WORK);
    fs::create_dir_all(&work).map_err(OpenError::from)?;
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(work.join("lock"))
        .map_err(OpenError::from)?;
    let start = Instant::now();
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(f),
            Err(fs::TryLockError::WouldBlock) if start.elapsed() < Duration::from_secs(5) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(fs::TryLockError::WouldBlock) => {
                return Err(failed(
                    "another debi has this database open, and kept it for 5 seconds; try again",
                ));
            }
            Err(fs::TryLockError::Error(e)) => return Err(e.into()),
        }
    }
}

impl Store {
    /// A new database at `root`, which mustn't be there yet: its files, a git repository, and
    /// the first commit.
    pub fn create(root: &Path, db: &Database, who: Option<&Person>) -> Result<Store, OpenError> {
        if root.exists() {
            return Err(failed(format!(
                "{} is there already; a new database needs a new folder",
                root.display()
            )));
        }
        // Built hidden beside where it goes and renamed into place whole, so a half-made
        // database is never found.
        let parent = root.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(OpenError::from)?;
        let stem =
            root.file_name().ok_or_else(|| failed("a database needs a folder's name"))?.to_string_lossy();
        let work = parent.join(format!(".{stem}.new-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        let made = (|| -> Result<(), OpenError> {
            fs::create_dir_all(&work).map_err(OpenError::from)?;
            git::run(&work, &["init", "--quiet", "--initial-branch=main"]).map_err(failed)?;
            fs::write(work.join(".gitignore"), format!("/{WORK}/\n")).map_err(OpenError::from)?;
            let files = db.files();
            for (rel, text) in &files {
                let p = work.join(rel);
                fs::create_dir_all(p.parent().unwrap()).map_err(OpenError::from)?;
                core_keep::save(&p, text.as_bytes()).map_err(OpenError::from)?;
            }
            let mut paths: Vec<String> = files.into_keys().collect();
            paths.push(".gitignore".into());
            let msg = format!("{}: made", db.config.name);
            git::commit(&work, &paths, &msg, who).map_err(failed)?;
            core_keep::rename_new(&work, root).map_err(OpenError::from)?;
            Ok(())
        })();
        if let Err(e) = made {
            let _ = fs::remove_dir_all(&work);
            return Err(e);
        }
        Store::open(root)
    }

    /// The database at `root`, put right after a stop part way through writing, and checked
    /// whole. A file that doesn't fit keeps it closed, saying where.
    pub fn open(root: &Path) -> Result<Store, OpenError> {
        if !root.join(CONFIG).exists() {
            return Err(failed(format!("{} isn't a debi database: it has no {CONFIG}", root.display())));
        }
        if !root.join(".git").exists() {
            return Err(failed(format!(
                "{} isn't in git; debi keeps a database in a repository of its own",
                root.display()
            )));
        }
        let lock = lock(root)?;
        let mut found = Vec::new();
        let config = Config::parse(&read_text(&root.join(CONFIG))?).map_err(|e| {
            OpenError::Misfits(vec![FileMisfit {
                file: CONFIG.into(),
                misfit: db_core::table::Misfit::new(e),
            }])
        })?;
        let read_only = away(&config);
        if read_only.is_none() {
            recover(root, &mut found).map_err(failed)?;
        }
        let files = read_files(root)?;
        let db = Database::load(&files).map_err(OpenError::Misfits)?;
        if read_only.is_none() {
            // Changed by hand, and fits: committed as found, so git and the files agree.
            found.extend(commit_found(root, "found at start").map_err(failed)?);
        }
        let engine = Engine::load(&db).map_err(failed)?;
        Ok(Store {
            root: root.into(),
            db,
            engine,
            read_only,
            found,
            stop_at: None,
            disk: Some(files),
            misfit: None,
            _lock: lock,
        })
    }

    /// The files read again, for a server: they may have changed under it (a `git pull`, an
    /// editor, a hand). What fits is taken and committed as found; what doesn't is left as it
    /// is on disk, and nothing is written until it's put right. An error is the disk or git
    /// failing, with nothing taken: ask again.
    pub fn reread(&mut self) -> Result<Reread, String> {
        let files = match read_files(&self.root) {
            Ok(f) => f,
            Err(OpenError::Misfits(m)) => {
                let why = said(&m);
                let news = self.disk.is_some() || self.misfit.as_ref() != Some(&why);
                self.disk = None;
                self.misfit = Some(why.clone());
                return Ok(if news { Reread::Misfit(why) } else { Reread::Same });
            }
            Err(e) => return Err(e.to_string()),
        };
        if self.disk.as_ref() == Some(&files) {
            return Ok(Reread::Same);
        }
        let db = match Database::load(&files) {
            Ok(db) => db,
            Err(m) => {
                let why = said(&m);
                self.disk = Some(files);
                self.misfit = Some(why.clone());
                return Ok(Reread::Misfit(why));
            }
        };
        let read_only = away(&db.config);
        let engine = Engine::load(&db)?;
        if read_only.is_none() {
            commit_found(&self.root, "found on disk")?;
        }
        self.db = db;
        self.engine = engine;
        self.read_only = read_only;
        self.disk = Some(files);
        self.misfit = None;
        Ok(Reread::Took)
    }

    /// Why nothing can be written here, if it can't: the home is elsewhere, or the files on
    /// disk don't fit.
    pub fn unwritable(&self) -> Option<String> {
        self.read_only.clone().or_else(|| {
            self.misfit.as_ref().map(|m| {
                format!("its files on disk don't fit, and nothing is written until they're put right: {m}")
            })
        })
    }

    /// Who last changed a record, and when, from history: the newest commit in which its row
    /// differs from the one before.
    pub fn last_change(&self, table: &str, id: &Id) -> Option<(SystemTime, String)> {
        let path = db::csv_path(table);
        let out = git::run(&self.root, &["log", "-n200", "--format=%H%x1f%ct%x1f%an", "--", &path]).ok()?;
        let row = |rev: String| {
            let text = git::run(&self.root, &["show", &rev]).ok()?;
            old_row(&text, table, id).ok().flatten().map(|o| o.fields)
        };
        out.lines().find_map(|l| {
            let f: Vec<&str> = l.split('\x1f').collect();
            let [c, at, who] = f[..] else { return None };
            (row(format!("{c}:{path}")) != row(format!("{c}^:{path}"))).then(|| stamp(at, who))?
        })
    }

    /// Who last changed a view, and when, from history.
    pub fn view_change(&self, name: &str) -> Option<(SystemTime, String)> {
        let path = db::view_path(name);
        let out = git::run(&self.root, &["log", "-n1", "--format=%ct%x1f%an", "--", &path]).ok()?;
        let (at, who) = out.trim_end().split_once('\x1f')?;
        stamp(at, who)
    }

    /// Every one of debi's files in the folder at `root`, as text, as they are on disk: for a
    /// test that a copy is the server's, byte for byte.
    pub fn files_of(root: &Path) -> Files {
        read_files(root).unwrap_or_default()
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn read_only(&self) -> Option<&str> {
        self.read_only.as_deref()
    }

    /// Who `who` is on the team, for a commit's author.
    pub fn person(&self, who: Option<&str>) -> Result<Option<Person>, String> {
        who.map(|w| self.db.config.person(w).cloned()).transpose()
    }

    /// A change kept, in the order of writing; or refused, with nothing written.
    pub fn keep(&mut self, change: &Change, who: Option<&Person>) -> Result<Kept, KeepError> {
        self.writable()?;
        let mut next = self.db.clone();
        let kept = next.apply(change).map_err(KeepError::Refused)?;
        let paths: Vec<String> = kept.tables.iter().map(|t| db::csv_path(t)).collect();
        self.write(next, &paths, &kept.message, who)?;
        self.engine.apply(&self.db, &kept.tables).map_err(broke)?;
        Ok(kept)
    }

    /// A new table, its schema and rows, kept in one commit.
    pub fn add_table(&mut self, t: Table, who: Option<&Person>) -> Result<String, KeepError> {
        self.writable()?;
        let name = t.name.clone();
        if self.db.tables.contains_key(&name) || self.db.views.contains_key(&name) {
            return Err(refused(format!("there's a {name} already")));
        }
        let mut next = self.db.clone();
        let rows = t.rows.len();
        next.tables.insert(name.clone(), t);
        let wrong = next.misfits();
        if !wrong.is_empty() {
            return Err(KeepError::Refused(Refusal::Problems(
                wrong.into_iter().map(|why| db_core::Problem { field: None, why }).collect(),
            )));
        }
        let msg = format!("{name}: made, with {rows} record{}", if rows == 1 { "" } else { "s" });
        self.write(next, &[db::schema_path(&name), db::csv_path(&name)], &msg, who)?;
        self.engine.apply(&self.db, std::slice::from_ref(&name)).map_err(broke)?;
        Ok(msg)
    }

    /// A view saved under `name`, new or over the one of that name.
    pub fn save_view(&mut self, name: &str, v: View, who: Option<&Person>) -> Result<String, KeepError> {
        self.writable()?;
        self.db.check_view(name, &v).map_err(refused)?;
        let mut next = self.db.clone();
        let verb = if next.views.insert(name.into(), v).is_some() { "changed" } else { "saved" };
        let msg = format!("views: {name} {verb}");
        self.write(next, &[db::view_path(name)], &msg, who)?;
        Ok(msg)
    }

    /// `debi.toml` changed: the push, the team.
    pub fn set_config(&mut self, c: Config, message: &str, who: Option<&Person>) -> Result<(), KeepError> {
        self.writable()?;
        let mut next = self.db.clone();
        next.config = c;
        self.write(next, &[CONFIG.into()], message, who)
    }

    fn writable(&self) -> Result<(), KeepError> {
        if let Some(why) = self.unwritable() {
            return Err(KeepError::ReadOnly(why));
        }
        // The last look before writing, so a change made on disk is never written over.
        if read_files(&self.root).ok() != self.disk {
            return Err(KeepError::ReadOnly("its files have just changed on disk: try again".into()));
        }
        Ok(())
    }

    fn stop(&self, s: Step) -> Result<(), KeepError> {
        if self.stop_at == Some(s) { Err(KeepError::Stopped(s)) } else { Ok(()) }
    }

    /// The order of writing, for the files `paths` of `next`.
    fn write(
        &mut self,
        next: Database,
        paths: &[String],
        message: &str,
        who: Option<&Person>,
    ) -> Result<(), KeepError> {
        let files = next.files();
        let work = self.root.join(WORK);
        let stage = work.join("stage");
        // Staged: each file whole, synced, beside nothing that matters.
        for p in paths {
            let s = stage.join(p);
            fs::create_dir_all(s.parent().unwrap())?;
            match files.get(p) {
                Some(text) => core_keep::save(&s, text.as_bytes())?,
                None => return Err(broke(format!("{p}: nothing to write"))),
            }
        }
        self.stop(Step::Staged)?;
        // Journaled: from here the change is as good as kept.
        let j = Journal { message: message.into(), author: who.cloned(), files: paths.to_vec() };
        core_keep::save(work.join("journal"), j.write().as_bytes())?;
        self.stop(Step::Journaled)?;
        for (n, p) in paths.iter().enumerate() {
            place(&self.root, p)?;
            self.stop(Step::Renamed(n + 1))?;
        }
        git::commit(&self.root, paths, message, who).map_err(broke)?;
        if let Some(disk) = &mut self.disk {
            for p in paths {
                disk.insert(p.clone(), files[p].clone());
            }
        }
        self.db = next;
        self.stop(Step::Committed)?;
        clear(&self.root)?;
        self.stop(Step::Cleared)?;
        Ok(())
    }

    /// The history of the database, or of a table, or of one record: newest first.
    pub fn log(&self, table: Option<&str>, id: Option<&Id>, most: usize) -> Result<Vec<Entry>, String> {
        let n = format!("-n{most}");
        let mut args = vec!["log", "--date=format:%Y-%m-%d %H:%M", "--format=%h%x1f%ad%x1f%an%x1f%s", &n];
        let g;
        if let Some(i) = id {
            g = format!("-G^{i},");
            args.push(&g);
        }
        let p;
        if let Some(t) = table {
            args.push("--");
            p = db::csv_path(t);
            args.push(&p);
        }
        let out = git::run(&self.root, &args)?;
        Ok(out
            .lines()
            .filter_map(|l| {
                let f: Vec<&str> = l.split('\x1f').collect();
                (f.len() == 4).then(|| Entry {
                    commit: f[0].into(),
                    when: f[1].into(),
                    who: f[2].into(),
                    message: f[3].into(),
                })
            })
            .collect())
    }

    /// A removed record and the line items that went with it, as they were the moment before.
    pub fn removed(&self, table: &str, id: &Id) -> Result<Vec<Old>, String> {
        self.db.table(table)?;
        if self.db.tables[table].rows.contains_key(id) {
            return Err(format!("{id} is in {table} now; nothing to restore"));
        }
        let path = db::csv_path(table);
        let g = format!("-G^{id},");
        let commits = git::run(&self.root, &["log", "--format=%H", &g, "--", &path])?;
        for c in commits.lines() {
            let Ok(before) = git::run(&self.root, &["show", &format!("{c}^:{path}")]) else { continue };
            let Some(rec) = old_row(&before, table, id)? else { continue };
            let after = git::run(&self.root, &["show", &format!("{c}:{path}")]).unwrap_or_default();
            if old_row(&after, table, id)?.is_some() {
                continue;
            }
            let mut out = vec![rec];
            for (items, by) in self.db.items_tables(table) {
                let Ok(text) = git::run(&self.root, &["show", &format!("{c}^:{}", db::csv_path(items))])
                else {
                    continue;
                };
                for o in old_rows(&text, items)? {
                    let mine = o.fields.iter().any(|(f, v)| f == by && v == id.as_str());
                    if mine && !self.db.tables[items].rows.contains_key(&o.id) {
                        out.push(o);
                    }
                }
            }
            return Ok(out);
        }
        Err(format!("{table} never had a record {id} that was removed"))
    }

    /// `git push`, to the remote `origin`.
    pub fn push(&self) -> Result<String, String> {
        self.has_remote()?;
        git::run(&self.root, &["push", "--quiet", "origin", "HEAD"]).map_err(|e| {
            if e.contains("rejected") || e.contains("non-fast-forward") || e.contains("fetch first") {
                format!(
                    "the remote has changes this database hasn't, so nothing was pushed. With one home that's rare; it's git's to put right, by hand, in {}",
                    self.root.display()
                )
            } else {
                e
            }
        })?;
        Ok("pushed".into())
    }

    /// `git pull --ff-only`, then every file read and checked again. A pull that brings a file
    /// that doesn't fit says so, and the database is closed until it's put right.
    pub fn pull(&mut self) -> Result<String, String> {
        self.has_remote()?;
        let before = git::run(&self.root, &["rev-parse", "HEAD"]).unwrap_or_default();
        git::run(&self.root, &["pull", "--quiet", "--ff-only", "origin", "HEAD"]).map_err(|e| {
            format!("{e}\nNothing changed here. If both have moved on, it's git's to put right, by hand")
        })?;
        let after = git::run(&self.root, &["rev-parse", "HEAD"]).unwrap_or_default();
        if let Reread::Misfit(why) = self.reread()? {
            return Err(format!("pulled, and now its files don't fit: {why}"));
        }
        Ok(if before == after { "up to date".into() } else { "pulled".into() })
    }

    /// The commit the database is at, short.
    pub fn head(&self) -> String {
        git::run(&self.root, &["rev-parse", "--short=12", "HEAD"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }

    /// How many commits the remote hasn't had, as far as this machine knows; none without a
    /// remote.
    pub fn unpushed(&self) -> Option<u32> {
        self.remote()?;
        let branch = git::run(&self.root, &["symbolic-ref", "--short", "HEAD"]).ok()?;
        let theirs = format!("refs/remotes/origin/{}", branch.trim());
        let range = if git::run(&self.root, &["rev-parse", "--verify", "--quiet", &theirs]).is_ok() {
            format!("{theirs}..HEAD")
        } else {
            "HEAD".into()
        };
        git::run(&self.root, &["rev-list", "--count", &range]).ok()?.trim().parse().ok()
    }

    pub fn remote(&self) -> Option<String> {
        git::run(&self.root, &["remote", "get-url", "origin"]).ok().map(|s| s.trim().to_string())
    }

    /// The remote set, and how it's pushed, in one commit of `debi.toml`.
    pub fn set_remote(&mut self, url: &str, push: Push, who: Option<&Person>) -> Result<String, KeepError> {
        self.writable()?;
        let r = if self.remote().is_some() {
            git::run(&self.root, &["remote", "set-url", "origin", url])
        } else {
            git::run(&self.root, &["remote", "add", "origin", url])
        };
        r.map_err(broke)?;
        let mut c = self.db.config.clone();
        let old = c.push;
        c.push = push;
        let how = match push {
            Push::Asked => "pushed when asked",
            Push::Auto => "pushed after every change",
        };
        if old != push {
            self.set_config(c, &format!("debi: the remote {how}"), who)?;
        }
        Ok(format!("the remote is {url}, {how}"))
    }

    fn has_remote(&self) -> Result<(), String> {
        match self.remote() {
            Some(_) => Ok(()),
            None => Err("no remote yet: debi remote DB URL adds one".into()),
        }
    }
}

fn refused(why: impl Into<String>) -> KeepError {
    KeepError::Refused(Refusal::Problems(vec![db_core::Problem { field: None, why: why.into() }]))
}

/// One commit in the history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub commit: String,
    pub when: String,
    pub who: String,
    pub message: String,
}

/// A file as it's said in a commit: `people`, `people's schema`, `people's layout`, `the view
/// london`.
fn short(p: &str) -> String {
    let stem = |d: &str, e: &str| p.strip_prefix(d).and_then(|f| f.strip_suffix(e)).map(String::from);
    if let Some(t) = stem("tables/", ".csv") {
        t
    } else if let Some(t) = stem("tables/", ".toml") {
        format!("{t}'s schema")
    } else if let Some(t) = stem("layouts/", ".toml") {
        format!("{t}'s layout")
    } else if let Some(v) = stem("views/", ".toml") {
        format!("the view {v}")
    } else {
        p.into()
    }
}

/// Why a database whose home is elsewhere opens read only here.
fn away(c: &Config) -> Option<String> {
    let here = host();
    (c.home != here)
        .then(|| format!("this database's home is {}, and this is {here}: here it opens read only", c.home))
}

/// debi's own files changed by hand, committed as they are: what the commit says, if there was
/// one.
fn commit_found(root: &Path, when: &str) -> Result<Option<String>, String> {
    let changed = dirty(root)?;
    if changed.is_empty() {
        return Ok(None);
    }
    let names: Vec<String> = changed.iter().map(|p| short(p)).collect();
    let msg = format!("{when}: {}", db::and_list(&names.iter().map(String::as_str).collect::<Vec<_>>()));
    Ok(git::commit(root, &changed, &msg, None)?.then_some(msg))
}

/// Every misfit, on one line.
fn said(m: &[FileMisfit]) -> String {
    m.iter().map(ToString::to_string).collect::<Vec<_>>().join("; ")
}

fn stamp(secs: &str, who: &str) -> Option<(SystemTime, String)> {
    Some((UNIX_EPOCH + Duration::from_secs(secs.parse().ok()?), who.to_string()))
}

/// A staged file renamed into place, and its folder synced.
fn place(root: &Path, rel: &str) -> io::Result<()> {
    let from = root.join(WORK).join("stage").join(rel);
    let to = root.join(rel);
    let dir = to.parent().unwrap();
    fs::create_dir_all(dir)?;
    fs::rename(&from, &to)?;
    File::open(dir)?.sync_all()
}

/// The journal and the stage taken away, the folder synced.
fn clear(root: &Path) -> io::Result<()> {
    let work = root.join(WORK);
    match fs::remove_file(work.join("journal")) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    File::open(&work)?.sync_all()?;
    let _ = fs::remove_dir_all(work.join("stage"));
    Ok(())
}

/// At start: a journal finished, or a stage with none thrown away.
fn recover(root: &Path, found: &mut Vec<String>) -> Result<(), String> {
    let work = root.join(WORK);
    let jp = work.join("journal");
    if jp.exists() {
        let text = fs::read_to_string(&jp).map_err(|e| e.to_string())?;
        let j = Journal::parse(&text)
            .map_err(|e| format!("{WORK}/journal doesn't read ({e}); look at it by hand"))?;
        for p in &j.files {
            if !is_debis(p) {
                return Err(format!("{WORK}/journal names {p}, which isn't debi's; look at it by hand"));
            }
            if work.join("stage").join(p).exists() {
                place(root, p).map_err(|e| e.to_string())?;
            }
        }
        if git::commit(root, &j.files, &j.message, j.author.as_ref())? {
            found.push(format!("found at start, and kept: {}", j.message));
        }
        clear(root).map_err(|e| e.to_string())?;
    } else if work.join("stage").exists() {
        fs::remove_dir_all(work.join("stage")).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// debi's own files that git says have changed, or are new and not ignored.
fn dirty(root: &Path) -> Result<Vec<String>, String> {
    let out = git::run(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames"])?;
    Ok(out.split('\0').filter(|l| l.len() > 3).map(|l| l[3..].to_string()).filter(|p| is_debis(p)).collect())
}

/// A CSV's rows as they were written, field names to text, for a restore: read without the
/// schema of now, which may have changed since.
fn old_rows(text: &str, table: &str) -> Result<Vec<Old>, String> {
    let lines = csv::read(text)?;
    let Some((head, body)) = lines.split_first() else { return Ok(vec![]) };
    let mut out = Vec::new();
    for l in body {
        let Some(Ok(id)) = l.fields.first().map(|s| Id::parse(s)) else { continue };
        let fields = head.fields.iter().zip(&l.fields).skip(1).map(|(h, v)| (h.clone(), v.clone())).collect();
        out.push(Old { table: table.into(), id, fields });
    }
    Ok(out)
}

fn old_row(text: &str, table: &str, id: &Id) -> Result<Option<Old>, String> {
    Ok(old_rows(text, table)?.into_iter().find(|o| &o.id == id))
}

/// The journal: what a keep was doing, so a start can finish it.
mod journal {
    use db_core::Person;
    use db_core::text::{list, quote};
    use serde::Deserialize;

    pub struct Journal {
        pub message: String,
        pub author: Option<Person>,
        pub files: Vec<String>,
    }

    #[derive(Deserialize)]
    struct Raw {
        message: String,
        author: Option<String>,
        email: Option<String>,
        files: Vec<String>,
    }

    impl Journal {
        pub fn write(&self) -> String {
            let mut o = format!("message = {}\n", quote(&self.message));
            if let Some(p) = &self.author {
                o.push_str(&format!("author = {}\nemail = {}\n", quote(&p.name), quote(&p.email)));
            }
            o.push_str(&format!("files = {}\n", list(&self.files)));
            o
        }

        pub fn parse(t: &str) -> Result<Journal, String> {
            let r: Raw = toml::from_str(t).map_err(|e| e.message().to_string())?;
            let author = match (r.author, r.email) {
                (Some(name), Some(email)) => Some(Person { name, email }),
                _ => None,
            };
            Ok(Journal { message: r.message, author, files: r.files })
        }
    }
}
