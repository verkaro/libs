//! The store in scratch databases, git with a scratch HOME and config, never a real remote.
//! The heart of it: a keep stopped after every step of writing, as a kill would stop it, then
//! opened again, whole.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Once;

use db_core::db::{Change, Edit, NewItem};
use db_core::{Database, Id, Person, Push, template};
use db_store::{KeepError, OpenError, Step, Store, git, host};

static SCRATCH: Once = Once::new();

/// A test's own folder, under cargo's scratch in `target/`, taken away when the test ends.
struct Dir(PathBuf);

impl std::ops::Deref for Dir {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A folder of its own for each test, and git pointed at a config there, before any git runs.
fn scratch(name: &str) -> Dir {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("db-store-{}", std::process::id()));
    SCRATCH.call_once(|| {
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let cfg = base.join("gitconfig");
        fs::write(
            &cfg,
            "[user]\n\tname = Test Runner\n\temail = runner@example.org\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        // SAFETY: set once, before any test's git runs: every test waits on this Once first.
        unsafe {
            std::env::set_var("GIT_CONFIG_GLOBAL", &cfg);
            std::env::set_var("GIT_CONFIG_NOSYSTEM", "1");
            std::env::set_var("HOME", &base);
        }
    });
    let d = base.join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn sample() -> Database {
    template::make("sample-contacts", "contacts", &host()).unwrap()
}

fn ada() -> Person {
    Person { name: "Ada Byron".into(), email: "ada@example.org".into() }
}

fn id(s: &str) -> Id {
    Id::parse(s).unwrap()
}

fn log(root: &Path) -> Vec<String> {
    git(root, &["log", "--format=%an|%s"]).unwrap().lines().map(String::from).collect()
}

fn clean(root: &Path) -> bool {
    git(root, &["status", "--porcelain"]).unwrap().trim().is_empty()
}

/// Every file of debi's on disk, as text.
fn on_disk(root: &Path, db: &Database) -> bool {
    db.files().iter().all(|(p, t)| fs::read_to_string(root.join(p)).ok().as_deref() == Some(t.as_str()))
}

#[test]
fn made_and_opened_whole() {
    let dir = scratch("made");
    let root = dir.join("contacts");
    let db = sample();
    let s = Store::create(&root, &db, Some(&ada())).unwrap();
    assert_eq!(s.db(), &db);
    assert!(on_disk(&root, &db));
    assert_eq!(log(&root), ["Ada Byron|contacts: made"]);
    assert!(clean(&root));
    drop(s);
    // Never over a folder that's there.
    assert!(Store::create(&root, &db, None).is_err());
    let again = Store::open(&root).unwrap();
    assert!(again.found.is_empty());
    assert_eq!(again.db(), &db);
}

#[test]
fn a_keep_is_committed_by_its_person() {
    let dir = scratch("keep");
    let root = dir.join("contacts");
    let mut s = Store::create(&root, &sample(), None).unwrap();
    let k = s
        .keep(
            &Change::Set {
                table: "people".into(),
                id: id("5npd8ras"),
                edits: vec![Edit { field: "city".into(), text: "Margate".into() }],
                from: None,
            },
            Some(&ada()),
        )
        .unwrap();
    assert_eq!(k.message, "people: Odile Fenn, city changed");
    assert_eq!(log(&root)[0], "Ada Byron|people: Odile Fenn, city changed");
    assert!(clean(&root));
    assert!(!root.join(".debi/journal").exists() && !root.join(".debi/stage").exists());
    assert!(on_disk(&root, s.db()));
    let a = s.engine().read(s.db(), "SELECT city FROM people WHERE id = '5npd8ras'").unwrap();
    assert_eq!(a.rows, [["Margate"]]);

    // Refused: nothing written, nothing committed.
    let before = log(&root);
    let r = s.keep(
        &Change::Set {
            table: "people".into(),
            id: id("5npd8ras"),
            edits: vec![Edit { field: "since".into(), text: "yesterday".into() }],
            from: None,
        },
        None,
    );
    assert!(matches!(r, Err(KeepError::Refused(_))));
    assert_eq!(log(&root), before);
    assert!(clean(&root));
}

/// The change that touches two files: a person removed with their phones.
fn removal() -> Change {
    Change::Remove { table: "people".into(), id: id("2b7kq4mx") }
}

#[test]
fn killed_between_every_step_a_restart_is_whole() {
    let steps = [
        (Step::Staged, false),
        (Step::Journaled, true),
        (Step::Renamed(1), true),
        (Step::Renamed(2), true),
        (Step::Committed, true),
        (Step::Cleared, true),
    ];
    for (step, kept) in steps {
        let dir = scratch(&format!("kill-{step:?}"));
        let root = dir.join("contacts");
        let old = sample();
        let mut new = old.clone();
        new.apply(&removal()).unwrap();
        let mut s = Store::create(&root, &old, None).unwrap();
        s.stop_at = Some(step);
        assert!(matches!(s.keep(&removal(), Some(&ada())), Err(KeepError::Stopped(x)) if x == step));
        drop(s);

        let s = Store::open(&root).unwrap();
        let want = if kept { &new } else { &old };
        assert_eq!(s.db(), want, "after {step:?}");
        assert!(on_disk(&root, want), "after {step:?}");
        assert!(clean(&root), "after {step:?}: {}", git(&root, &["status", "--porcelain"]).unwrap());
        assert!(!root.join(".debi/journal").exists() && !root.join(".debi/stage").exists(), "after {step:?}");
        let l = log(&root);
        let msg = "Ada Byron|people: Ines Marlow removed, with 2 phones";
        assert_eq!(l.iter().filter(|x| *x == msg).count(), kept as usize, "after {step:?}: {l:?}");
        let finished = !s.found.is_empty();
        assert_eq!(
            finished,
            kept && step != Step::Committed && step != Step::Cleared,
            "after {step:?}: {:?}",
            s.found
        );
        // And it opens a third time with nothing more to do.
        drop(s);
        assert!(Store::open(&root).unwrap().found.is_empty());
    }
}

/// The change that makes rows in two tables: a person added with their phones.
fn sale_like() -> Change {
    let e = |f: &str, t: &str| Edit { field: f.into(), text: t.into() };
    Change::Add {
        table: "people".into(),
        edits: vec![e("name", "Pell Arden"), e("role", "actor")],
        items: vec![
            NewItem { table: "phones".into(), edits: vec![e("number", "07700 900111"), e("kind", "mobile")] },
            NewItem { table: "phones".into(), edits: vec![e("number", "0117 496 0000"), e("kind", "home")] },
        ],
    }
}

/// Pell Arden and their two phones, or no Pell Arden and no phone of theirs: never one without.
fn pell(db: &Database) -> Option<usize> {
    let people = &db.tables["people"];
    let found: Vec<&Id> = people.rows.keys().filter(|i| people.title(i) == "Pell Arden").collect();
    match found[..] {
        [] => {
            assert_eq!(db.tables["phones"].rows.len(), sample().tables["phones"].rows.len());
            None
        }
        [p] => Some(db.items_of("phones", p).len()),
        _ => panic!("two of Pell Arden"),
    }
}

#[test]
fn added_with_line_items_and_killed_between_every_step_a_restart_is_whole() {
    let steps = [
        (Step::Staged, false),
        (Step::Journaled, true),
        (Step::Renamed(1), true),
        (Step::Renamed(2), true),
        (Step::Committed, true),
        (Step::Cleared, true),
    ];
    for (step, kept) in steps {
        let dir = scratch(&format!("kill-add-{step:?}"));
        let root = dir.join("contacts");
        let mut s = Store::create(&root, &sample(), None).unwrap();
        s.stop_at = Some(step);
        assert!(matches!(s.keep(&sale_like(), Some(&ada())), Err(KeepError::Stopped(x)) if x == step));
        drop(s);

        let s = Store::open(&root).unwrap();
        assert_eq!(pell(s.db()), kept.then_some(2), "after {step:?}");
        assert!(on_disk(&root, s.db()), "after {step:?}");
        assert!(clean(&root), "after {step:?}: {}", git(&root, &["status", "--porcelain"]).unwrap());
        let l = log(&root);
        let msg = "Ada Byron|people: Pell Arden added, with 2 phones";
        assert_eq!(l.iter().filter(|x| *x == msg).count(), kept as usize, "after {step:?}: {l:?}");
    }

    // Kept whole, in one commit, the engine seeing both tables.
    let dir = scratch("add-items");
    let root = dir.join("contacts");
    let mut s = Store::create(&root, &sample(), None).unwrap();
    let k = s.keep(&sale_like(), Some(&ada())).unwrap();
    assert_eq!(k.tables, ["people", "phones"]);
    assert_eq!(log(&root)[0], "Ada Byron|people: Pell Arden added, with 2 phones");
    assert_eq!(log(&root).len(), 2);
    let a =
        s.engine().read(s.db(), &format!("SELECT count(*) FROM phones WHERE person = '{}'", k.id)).unwrap();
    assert_eq!(a.rows, [["2"]]);
}

#[test]
fn a_hand_edit_that_fits_is_committed_as_found() {
    let dir = scratch("hand");
    let root = dir.join("contacts");
    drop(Store::create(&root, &sample(), None).unwrap());
    let p = root.join("tables/people.csv");
    let t = fs::read_to_string(&p).unwrap().replace("Odile Fenn", "Odile Fenn-Hart");
    fs::write(&p, t).unwrap();
    let s = Store::open(&root).unwrap();
    assert_eq!(s.found, ["found at start: people"]);
    assert_eq!(log(&root)[0], "Test Runner|found at start: people");
    assert!(clean(&root));
    assert_eq!(s.db().tables["people"].title(&id("5npd8ras")), "Odile Fenn-Hart");
    drop(s);

    // A layout of one's own, put in by hand: kept, and drawn by.
    let mut l = sample().layout("people").unwrap();
    l.columns.truncate(2);
    fs::create_dir_all(root.join("layouts")).unwrap();
    fs::write(root.join("layouts/people.toml"), l.write()).unwrap();
    let s = Store::open(&root).unwrap();
    assert_eq!(s.found, ["found at start: people's layout"]);
    assert_eq!(s.db().layout("people").unwrap(), l);
}

#[test]
fn a_hand_edit_that_doesnt_fit_keeps_it_closed() {
    let dir = scratch("misfit");
    let root = dir.join("contacts");
    drop(Store::create(&root, &sample(), None).unwrap());
    let p = root.join("tables/people.csv");
    // Line 5: the note above it has two lines.
    let t = fs::read_to_string(&p).unwrap().replace("2023-09-02", "Sept 2");
    fs::write(&p, t).unwrap();
    let Err(OpenError::Misfits(m)) = Store::open(&root) else { panic!("opened") };
    let said = m[0].to_string();
    assert!(said.starts_with("tables/people.csv: line 5: since: "), "{said}");
    // Nothing committed for it.
    assert_eq!(log(&root).len(), 1);
}

#[test]
fn away_from_home_it_opens_read_only() {
    let dir = scratch("away");
    let root = dir.join("contacts");
    let mut db = sample();
    db.config.home = "the-studio-pc".into();
    drop(Store::create(&root, &db, None).unwrap());
    let mut s = Store::open(&root).unwrap();
    assert!(s.read_only().unwrap().contains("home is the-studio-pc"));
    assert!(matches!(s.keep(&removal(), None), Err(KeepError::ReadOnly(_))));
    assert_eq!(log(&root).len(), 1);
}

#[test]
fn removed_and_restored_with_line_items() {
    let dir = scratch("restore");
    let root = dir.join("contacts");
    let mut s = Store::create(&root, &sample(), None).unwrap();
    let ines = id("2b7kq4mx");
    let before = s.db().clone();
    s.keep(&removal(), Some(&ada())).unwrap();
    // Something else changed after, so history isn't just one step back.
    s.keep(
        &Change::Set {
            table: "people".into(),
            id: id("3hw9fz2c"),
            edits: vec![Edit { field: "city".into(), text: "Bath".into() }],
            from: None,
        },
        None,
    )
    .unwrap();
    let old = s.removed("people", &ines).unwrap();
    assert_eq!(old.len(), 3, "{old:?}");
    let k = s.keep(&Change::Restore { records: old }, Some(&ada())).unwrap();
    assert_eq!(k.message, "people: Ines Marlow restored, with 2 phones");
    assert_eq!(s.db().tables["phones"], before.tables["phones"]);
    assert_eq!(s.db().tables["people"].rows[&ines], before.tables["people"].rows[&ines]);
    assert!(s.removed("people", &ines).unwrap_err().contains("in people now"));
    assert!(s.removed("people", &id("zzzzzzzz")).unwrap_err().contains("never had"));

    // The record's own history.
    let h: Vec<String> =
        s.log(Some("people"), Some(&ines), 10).unwrap().into_iter().map(|e| e.message).collect();
    assert_eq!(
        h,
        [
            "people: Ines Marlow restored, with 2 phones",
            "people: Ines Marlow removed, with 2 phones",
            "contacts: made"
        ]
    );
}

#[test]
fn pushed_and_pulled_through_a_scratch_remote() {
    let dir = scratch("remote");
    let bare = dir.join("remote.git");
    git(&dir, &["init", "--quiet", "--bare", bare.to_str().unwrap()]).unwrap();
    let root = dir.join("contacts");
    let mut s = Store::create(&root, &sample(), None).unwrap();
    assert!(s.push().unwrap_err().contains("no remote yet"));
    s.set_remote(bare.to_str().unwrap(), Push::Asked, None).unwrap();
    assert_eq!(s.push().unwrap(), "pushed");

    // A clone elsewhere, its home not here: read only, kept up to date by pulling.
    let clone = dir.join("clone");
    git(&dir, &["clone", "--quiet", bare.to_str().unwrap(), clone.to_str().unwrap()]).unwrap();
    s.keep(&removal(), None).unwrap();
    s.push().unwrap();
    let mut c = Store::open(&clone).unwrap();
    assert_eq!(c.db().tables["people"].rows.len(), 5);
    assert_eq!(c.pull().unwrap(), "pulled");
    assert_eq!(c.db().tables["people"].rows.len(), 4);
    assert_eq!(c.pull().unwrap(), "up to date");

    // The remote moved on by hand: a push is refused, nothing lost.
    let other = dir.join("other");
    git(&dir, &["clone", "--quiet", bare.to_str().unwrap(), other.to_str().unwrap()]).unwrap();
    fs::write(other.join("README"), "by hand\n").unwrap();
    git(&other, &["add", "README"]).unwrap();
    git(&other, &["commit", "--quiet", "-m", "by hand"]).unwrap();
    git(&other, &["push", "--quiet", "origin", "HEAD"]).unwrap();
    s.keep(
        &Change::Set {
            table: "people".into(),
            id: id("3hw9fz2c"),
            edits: vec![Edit { field: "city".into(), text: "Bath".into() }],
            from: None,
        },
        None,
    )
    .unwrap();
    assert!(s.push().unwrap_err().contains("the remote has changes"));
}
