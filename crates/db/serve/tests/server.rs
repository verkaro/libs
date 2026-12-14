//! `debi serve` in-process, on scratch databases with git's config, host, dates and time zone
//! fixed, so what it sends is the same bytes on any machine. `page_protocol` pins it in
//! `tests/golden.txt`, and the `page_protocol_*` tests the servers' contract between clients,
//! through the suite's test kit, in `tests/contract/`
//! (`BLESS=1 cargo test -p db-serve --test server` writes them again).

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, UNIX_EPOCH};

use db_core::{Id, Person, Table, template};
use db_serve::{Debi, Remote, Reply, Running, load, start};
use db_store::{Store, git};
use serde_json::{Value, json};
use web_serve::kit::{Kit, KitClient, golden};
use web_serve::{Clients, Tool};
use web_ws::client::{self, Msg};

static SCRATCH: Once = Once::new();

/// A test's folder of databases, under cargo's scratch, taken away when the test ends.
struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn scratch(name: &str) -> Dir {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("db-serve-{}", std::process::id()));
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
            std::env::set_var("DEBI_HOST", "testhost");
            // Fixed dates make fixed commits, so the golden file's heads don't move.
            std::env::set_var("GIT_AUTHOR_DATE", "2026-11-28T12:00:00Z");
            std::env::set_var("GIT_COMMITTER_DATE", "2026-11-28T12:00:00Z");
            std::env::set_var("TZ", "UTC");
        }
    });
    let d = base.join(name);
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// The sample of made-up people, with a team of two, at `folder/name`.
fn sample(folder: &Path, name: &str) {
    let mut db = template::make("sample-contacts", name, "testhost").unwrap();
    db.config.team = vec![
        Person { name: "Ada Byron".into(), email: "ada@example.org".into() },
        Person { name: "Bo Ree".into(), email: "bo@example.org".into() },
    ];
    drop(Store::create(&folder.join(name), &db, None).unwrap());
}

/// 2026-11-28 12:00 UTC, where the server's clock stands.
fn noon() -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_795_867_200)
}

fn serve(folder: &Path) -> Running {
    let run = start(folder, &[], "127.0.0.1:0", true).unwrap();
    run.debi.set_clock(noon());
    run
}

/// The sample's version of a person, as it's made.
fn first(id: &str) -> String {
    let db = template::make("sample-contacts", "contacts", "testhost").unwrap();
    db.tables["people"].version(&Id::parse(id).unwrap()).unwrap()
}

/// A raw client, for the golden file: what comes, as text.
struct Raw {
    r: client::Reader,
    w: client::Writer,
}

impl Raw {
    fn connect(run: &Running) -> Raw {
        let (r, w) = client::connect(&run.addr.to_string(), "/ws").unwrap();
        r.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        Raw { r, w }
    }

    fn take(&mut self, n: usize) -> Vec<String> {
        (0..n)
            .map(|_| match self.r.read().unwrap() {
                Msg::Text(t) => t,
                Msg::Binary(_) => panic!("binary"),
            })
            .collect()
    }

    /// Nothing more comes within a moment.
    fn quiet(&mut self) {
        self.r.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        assert!(self.r.read().is_err(), "something more came");
        self.r.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    }

    fn send(&self, v: &Value) {
        self.w.send_text(&v.to_string()).unwrap();
    }
}

fn kinds(texts: &[String]) -> Vec<String> {
    texts
        .iter()
        .map(|t| serde_json::from_str::<Value>(t).unwrap()["type"].as_str().unwrap().to_string())
        .collect()
}

struct Golden(String);

impl Golden {
    fn step(&mut self, what: &str, texts: &[String]) {
        self.0 += &format!("# {what}\n");
        for t in texts {
            self.0 += t;
            self.0.push('\n');
        }
    }

    fn cmd(&mut self, c: &mut Raw, cmd: Value, n: usize) -> Vec<String> {
        c.send(&cmd);
        let got = c.take(n);
        self.step(&cmd.to_string(), &got);
        got
    }
}

#[test]
fn page_protocol() {
    let dir = scratch("golden");
    sample(&dir.0, "contacts");
    let run = serve(&dir.0);
    let mut a = Raw::connect(&run);
    let mut g = Golden(String::new());
    let hello = a.take(1);
    assert_eq!(kinds(&hello), ["server"]);
    g.step("on connecting", &hello);

    let (tomas, ines) = (first("3hw9fz2c"), first("2b7kq4mx"));
    let set = |fields: Value, from: &str| json!({"cmd": "set", "db": "contacts", "table": "people", "id": "3hw9fz2c", "fields": fields, "from": from});
    let remove =
        json!({"cmd": "remove", "db": "contacts", "table": "people", "id": "2b7kq4mx", "from": ines});

    let got = g.cmd(&mut a, json!({"cmd": "open", "db": "contacts"}), 4);
    assert_eq!(kinds(&got), ["files", "remote", "presence", "done"]);
    // Before it has said who it is, it watches.
    g.cmd(&mut a, set(json!({"city": "Bath"}), &tomas), 1);
    let got = g.cmd(&mut a, json!({"cmd": "who", "user": "ada", "host": "tablet", "speaks": 2}), 2);
    assert_eq!(kinds(&got), ["presence", "done"]);
    g.cmd(&mut a, json!({"cmd": "who", "user": "bo", "host": "tablet", "speaks": 2}), 1);
    let got = g.cmd(&mut a, set(json!({"city": "Bath"}), &tomas), 3);
    assert_eq!(kinds(&got), ["files", "remote", "done"]);
    // From the version before: refused, with who, when and the record now.
    let got = g.cmd(&mut a, set(json!({"city": "Wells"}), &tomas), 1);
    let now = serde_json::from_str::<Value>(&got[0]).unwrap()["now"]["version"].as_str().unwrap().to_string();
    g.cmd(&mut a, json!({"cmd": "set", "db": "contacts", "table": "people", "id": "3hw9fz2c", "fields": {"city": "Wells"}}), 1);
    g.cmd(&mut a, set(json!({"since": "soon", "role": "dancer"}), &now), 1);
    let got = g.cmd(&mut a, remove.clone(), 3);
    assert_eq!(kinds(&got), ["files", "remote", "done"]);
    g.cmd(&mut a, remove, 1);
    g.cmd(&mut a, json!({"cmd": "restore", "db": "contacts", "table": "people", "id": "2b7kq4mx"}), 3);
    g.cmd(&mut a, json!({"cmd": "editing", "db": "contacts", "table": "people", "id": "3hw9fz2c"}), 1);
    let view = |role: &str| json!({"cmd": "view", "db": "contacts", "name": "actors", "view": format!("table = \"people\"\n\n[[filter]]\nfield = \"role\"\nhow = \"is\"\nvalue = \"{role}\"\n")});
    g.cmd(&mut a, view("actor"), 3);
    g.cmd(&mut a, view("agent"), 1);
    let mut over = view("agent");
    over["from"] = json!("000000000000");
    g.cmd(&mut a, over, 1);
    g.cmd(&mut a, json!({"cmd": "team", "db": "contacts", "name": "Cy Moss", "email": "cy@example.org"}), 3);
    g.cmd(&mut a, json!({"cmd": "log", "db": "contacts", "table": "people", "id": "2b7kq4mx"}), 1);
    g.cmd(&mut a, json!({"cmd": "push", "db": "contacts"}), 1);

    // A second client: told who's there, and everyone told it's come.
    let mut b = Raw::connect(&run);
    g.step("a second client, on connecting", &b.take(1));
    b.send(&json!({"cmd": "who", "user": "bo", "host": "deckbox", "speaks": 2}));
    g.step("it says who it is", &b.take(1));
    b.send(&json!({"cmd": "open", "db": "contacts"}));
    let got = b.take(4);
    // Its own files are the whole database: pinned by the first open, not again here.
    g.step("the second opens contacts: its presence and done", &got[2..]);
    g.step("the first is told", &a.take(1));
    b.send(&json!({"cmd": "close", "db": "contacts"}));
    g.step("the second closes it: only its done, since it no longer has it open", &b.take(1));
    g.step("the first is told", &a.take(1));
    drop(b);

    // An import in two parts: nothing back for the first.
    let schema = "title = \"item\"\n\n[[field]]\nname = \"item\"\ntype = \"text\"\nrequired = true\n";
    a.send(&json!({"cmd": "import", "db": "contacts", "table": "kit", "schema": schema, "csv": "id,item\n22222222,SM58\n", "more": true}));
    a.quiet();
    g.cmd(&mut a, json!({"cmd": "import", "db": "contacts", "table": "kit", "schema": schema, "csv": "id,item\n33333333,Rode NT1\n", "more": false}), 3);

    // An add's id is random, and so the commit it makes: pinned with them written as NEWID
    // and NEWHEAD, and last of the commits, so none after it moves.
    a.send(&json!({"cmd": "add", "db": "contacts", "table": "people", "fields": {"name": "Pell Arden", "role": "actor"}}));
    let got = a.take(3);
    let done: Value = serde_json::from_str(&got[2]).unwrap();
    let id = done["id"].as_str().unwrap().to_string();
    let mut files: Value = serde_json::from_str(&got[0]).unwrap();
    let head = files["head"].as_str().unwrap().to_string();
    // Rows go in order of id, so where the new one falls moves too: the files are pinned by
    // their names here, and the row looked for.
    let csv = files["files"]["tables/people.csv"].as_str().unwrap().to_string();
    assert!(csv.contains(&format!("\n{id},Pell Arden,actor,,,,,,,\n")), "{csv}");
    for (_, t) in files["files"].as_object_mut().unwrap() {
        *t = json!("(the table, with the new row)");
    }
    let mut got: Vec<String> =
        got.iter().map(|t| t.replace(&id, "NEWID").replace(&head, "NEWHEAD")).collect();
    got[0] = db_serve::wire(files).replace(&head, "NEWHEAD");
    g.step("add Pell Arden, an actor", &got);

    for bad in [
        json!({"cmd": "dance"}),
        json!({"no": "cmd"}),
        json!({"cmd": "open", "db": "nowhere"}),
        json!({"cmd": "who", "user": "ada byron", "host": "tablet", "speaks": 2}),
        json!({"cmd": "set", "db": "contacts", "table": "people", "id": "3hw9fz2c"}),
        json!({"cmd": "editing", "db": "contacts", "table": "people", "id": "zzzzzzzz"}),
        json!({"cmd": "new", "db": "contacts"}),
    ] {
        g.cmd(&mut a, bad, 1);
    }
    a.w.send_text("not json").unwrap();
    g.step("not json", &a.take(1));
    a.send(&json!({"cmd": "close", "db": "contacts"}));
    g.step("close", &a.take(1));
    a.send(&json!({"cmd": "set", "db": "contacts", "table": "people", "id": "3hw9fz2c", "fields": {"city": "Rye"}}));
    g.step("a change once it's closed", &a.take(1));
    run.stop();

    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden.txt");
    if std::env::var("BLESS").as_deref() == Ok("1") {
        fs::write(&file, &g.0).unwrap();
        return;
    }
    let want = fs::read_to_string(&file).expect("tests/golden.txt: run with BLESS=1 to write it");
    for (i, (x, y)) in g.0.lines().zip(want.lines()).enumerate() {
        assert_eq!(x, y, "golden.txt line {} differs", i + 1);
    }
    assert_eq!(g.0.lines().count(), want.lines().count(), "golden.txt's length differs");
}

fn set(r: &mut Remote, city: &str, from: &str) -> Reply {
    r.request(json!({"cmd": "set", "db": "contacts", "table": "people", "id": "3hw9fz2c", "fields": {"city": city}, "from": from}))
        .unwrap()
}

#[test]
fn two_people_on_one_record() {
    let dir = scratch("two");
    sample(&dir.0, "contacts");
    let run = serve(&dir.0);
    let at = run.addr.to_string();
    let mut ada = Remote::connect(&at).unwrap();
    let mut bo = Remote::connect(&at).unwrap();
    assert_eq!(ada.who("ada", "tablet", false).unwrap(), "you're ada@tablet");
    bo.who("bo", "deckbox", false).unwrap();
    ada.open("contacts").unwrap();
    bo.open("contacts").unwrap();
    let tomas = Id::parse("3hw9fz2c").unwrap();
    let began = ada.mirrors["contacts"].db.tables["people"].version(&tomas).unwrap();
    assert_eq!(bo.mirrors["contacts"].db.tables["people"].version(&tomas).unwrap(), began);

    // Ada says she's changing it; Bo sees.
    ada.send(json!({"cmd": "editing", "db": "contacts", "table": "people", "id": "3hw9fz2c"})).unwrap();
    bo.listen(Duration::from_millis(300)).unwrap();
    let p = &bo.mirrors["contacts"].presence;
    assert!(
        p.iter()
            .any(|x| x.name.as_deref() == Some("Ada Byron") && x.editing == Some(("people".into(), tomas))),
        "{p:?}"
    );

    assert!(matches!(set(&mut ada, "Bath", &began), Reply::Done { .. }));
    // Bo, from the version he began with: refused, and his copy is already the new one.
    let r = set(&mut bo, "Wells", &began);
    let Reply::Refused { now: Some(now), text } = r else { panic!("{r:?}") };
    assert_eq!(
        text,
        "people 3hw9fz2c changed since you began, by ada@tablet at 12:00: look at it again, then keep"
    );
    let mine = &bo.mirrors["contacts"].db;
    assert_eq!(mine.tables["people"].version(&tomas).unwrap(), now);
    assert_eq!(mine.shown("people", &tomas, "city"), "Bath");
    // From the version now, his is kept.
    assert!(matches!(set(&mut bo, "Wells", &now), Reply::Done { .. }));
    ada.listen(Duration::from_millis(300)).unwrap();
    assert_eq!(ada.mirrors["contacts"].db.shown("people", &tomas, "city"), "Wells");
    // Both copies are the server's files, byte for byte.
    let on_disk = Store::files_of(&dir.0.join("contacts"));
    assert_eq!(ada.mirrors["contacts"].files, on_disk);
    assert_eq!(bo.mirrors["contacts"].files, on_disk);
    // The commits are each person's.
    let who = git(&dir.0.join("contacts"), &["log", "-2", "--format=%an"]).unwrap();
    assert_eq!(who, "Bo Ree\nAda Byron\n");

    // Ada goes: Bo is told, and nothing of hers is left holding the record.
    ada.close();
    drop(ada);
    bo.listen(Duration::from_millis(500)).unwrap();
    assert!(bo.mirrors["contacts"].presence.iter().all(|x| x.user.as_deref() != Some("ada")));

    // The server started again has only history to say who: a name, and no machine.
    run.stop();
    let run = serve(&dir.0);
    let mut cy = Remote::connect(&run.addr.to_string()).unwrap();
    cy.who("ada", "tablet", false).unwrap();
    cy.open("contacts").unwrap();
    let Reply::Refused { text, now: Some(_) } = set(&mut cy, "Rye", &began) else { panic!() };
    assert_eq!(
        text,
        "people 3hw9fz2c changed since you began, by Bo Ree at 12:00: look at it again, then keep"
    );
    run.stop();
}

#[test]
fn away_from_home_and_closed() {
    let dir = scratch("away");
    let mut db = template::make("contacts", "elsewhere", "the-studio-pc").unwrap();
    db.config.team.clear();
    drop(Store::create(&dir.0.join("elsewhere"), &db, None).unwrap());
    sample(&dir.0, "broken");
    let p = dir.0.join("broken/tables/people.csv");
    fs::write(&p, fs::read_to_string(&p).unwrap().replace("450.00", "lots")).unwrap();
    let run = serve(&dir.0);
    let mut r = Remote::connect(&run.addr.to_string()).unwrap();
    let broken = r.databases.iter().find(|l| l.name == "broken").unwrap();
    assert!(broken.closed.as_deref().unwrap().contains("tables/people.csv: line 2: day_rate"), "{broken:?}");
    r.who("ada", "tablet", false).unwrap();
    let Err(e) = r.open("broken") else { panic!("opened") };
    assert!(e.starts_with("broken is closed"), "{e}");
    let away = r.databases.iter().find(|l| l.name == "elsewhere").unwrap();
    assert!(away.read_only.as_deref().unwrap().contains("home is the-studio-pc"));
    r.open("elsewhere").unwrap();
    let got = r
        .request(json!({"cmd": "add", "db": "elsewhere", "table": "people", "fields": {"name": "X"}}))
        .unwrap();
    let Reply::Refused { text, .. } = got else { panic!() };
    assert!(text.contains("opens read only"), "{text}");
    run.stop();
}

#[test]
fn a_database_that_pushes_by_itself() {
    let dir = scratch("push");
    sample(&dir.0, "contacts");
    let bare = dir.0.join("remote.git");
    git(&dir.0, &["init", "--quiet", "--bare", bare.to_str().unwrap()]).unwrap();
    let run = serve(&dir.0);
    run.debi.set_push_after(Duration::ZERO);
    let mut r = Remote::connect(&run.addr.to_string()).unwrap();
    r.who("ada", "tablet", false).unwrap();
    r.open("contacts").unwrap();
    let got = r
        .request(json!({"cmd": "remote", "db": "contacts", "url": bare.to_str().unwrap(), "push": "auto"}))
        .unwrap();
    assert!(matches!(got, Reply::Done { .. }), "{got:?}");
    assert!(matches!(set(&mut r, "Bath", &first("3hw9fz2c")), Reply::Done { .. }));
    // The next tick pushes, and says so.
    r.listen(Duration::from_millis(2500)).unwrap();
    let m = &r.mirrors["contacts"];
    assert_eq!((m.said.as_str(), m.unpushed), ("pushed", Some(0)), "{}", m.said);
    let theirs = git(&bare, &["log", "-1", "--format=%s"]).unwrap();
    assert_eq!(theirs, "people: Tomas Vey, city changed\n");
    run.stop();
}

#[test]
fn imported_in_parts_and_refused_whole() {
    let dir = scratch("import");
    sample(&dir.0, "contacts");
    let run = serve(&dir.0);
    let mut r = Remote::connect(&run.addr.to_string()).unwrap();
    r.who("ada", "tablet", false).unwrap();
    r.open("contacts").unwrap();
    // A reference to nobody, in the second part: nothing made.
    let schema = "[[field]]\nname = \"who\"\ntype = \"reference\"\ntable = \"people\"\n";
    let mut t =
        Table::read("bookings", db_core::Schema::parse(schema).unwrap(), "id,who\n22222222,2b7kq4mx\n")
            .unwrap();
    r.send(json!({"cmd": "import", "db": "contacts", "table": "bookings", "schema": schema, "csv": t.write(), "more": true})).unwrap();
    t.rows.clear();
    let t2 = Table::read("bookings", t.schema.clone(), "id,who\n33333333,zzzzzzzz\n").unwrap();
    let got = r.request(json!({"cmd": "import", "db": "contacts", "table": "bookings", "schema": schema, "csv": t2.write(), "more": false})).unwrap();
    let Reply::Refused { text, .. } = got else { panic!("{got:?}") };
    assert!(text.contains("refers to zzzzzzzz of people"), "{text}");
    assert!(!r.mirrors["contacts"].db.tables.contains_key("bookings"));
    run.stop();
}

/// A server on the sample, for the contract's transcripts: the suite's kit, its clock still,
/// and ticked by the test alone.
fn kit(name: &str) -> (Dir, Kit<Debi>) {
    let dir = scratch(name);
    sample(&dir.0, "contacts");
    let clients = Clients::new();
    let debi = load(&dir.0, &[], clients.clone(), true).unwrap();
    debi.set_clock(noon());
    (dir, Kit::start(debi, clients, 0))
}

/// A client, past what it's told on connecting, having said who it is.
fn join(kit: &Kit<Debi>, user: &str, host: &str) -> KitClient {
    let mut c = kit.client(user);
    c.skip(1);
    c.send(&format!(r#"{{"cmd":"who","user":"{user}","host":"{host}","speaks":2}}"#));
    c.read();
    c
}

/// Opens contacts, writing down all but the files.
fn open(c: &mut KitClient) {
    c.send(r#"{"cmd":"open","db":"contacts"}"#);
    c.skip(2);
    c.read();
    c.read();
}

fn city(city: &str, from: &str) -> String {
    format!(
        r#"{{"cmd":"set","db":"contacts","table":"people","id":"3hw9fz2c","fields":{{"city":"{city}"}},"from":"{from}"}}"#
    )
}

fn pinned(kit: &Kit<Debi>, name: &str) {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/contract/{name}.txt"));
    golden(&file, &kit.transcript.text());
}

#[test]
fn page_protocol_watcher() {
    let (dir, kit) = kit("watcher");
    let from = first("3hw9fz2c");
    // Not on the team: it opens and reads, and changes nothing.
    let mut zed = join(&kit, "zed", "phone");
    open(&mut zed);
    zed.send(&city("Wells", &from));
    zed.read();
    zed.send(r#"{"cmd":"new","db":"zeds","from":"empty"}"#);
    zed.read();
    zed.skip(1);
    // On the team, asking only to watch.
    let mut bo = kit.client("bo");
    bo.skip(1);
    bo.send(r#"{"cmd":"who","user":"bo","host":"deckbox","speaks":2,"watch":true}"#);
    bo.read();
    bo.send(r#"{"cmd":"new","db":"bos","from":"empty"}"#);
    bo.read();
    pinned(&kit, "watcher");
    assert!(dir.0.join("zeds").exists() && !dir.0.join("bos").exists());
}

#[test]
fn page_protocol_versions() {
    let (_dir, kit) = kit("versions");
    for (name, who) in [
        ("old", r#"{"cmd":"who","user":"ada","host":"tablet","speaks":1}"#),
        ("new", r#"{"cmd":"who","user":"ada","host":"tablet","speaks":4}"#),
        ("unsaid", r#"{"cmd":"who","user":"ada","host":"tablet"}"#),
        // Version 2, before an add's line items: still served whole (`OLDEST`).
        ("two", r#"{"cmd":"who","user":"ada","host":"tablet","speaks":2}"#),
    ] {
        let mut c = kit.client(name);
        c.skip(1);
        c.send(who);
        c.read();
        open(&mut c);
        c.send(&city("Wells", &first("3hw9fz2c")));
        c.read();
        c.leave();
    }
    pinned(&kit, "versions");
}

#[test]
fn page_protocol_stale() {
    let (_dir, kit) = kit("stale");
    let from = first("3hw9fz2c");
    let mut ada = join(&kit, "ada", "tablet");
    open(&mut ada);
    let mut bo = join(&kit, "bo", "deckbox");
    open(&mut bo);
    ada.skip(1);
    bo.send(&city("Bath", &from));
    bo.skip(2);
    bo.read();
    ada.skip(2);
    ada.send(&city("Wells", &from));
    ada.read();
    ada.send(&format!(
        r#"{{"cmd":"remove","db":"contacts","table":"people","id":"3hw9fz2c","from":"{from}"}}"#
    ));
    ada.read();
    // Removed since: nothing to show as it is now.
    let ines = first("2b7kq4mx");
    bo.send(&format!(
        r#"{{"cmd":"remove","db":"contacts","table":"people","id":"2b7kq4mx","from":"{ines}"}}"#
    ));
    bo.skip(2);
    bo.read();
    ada.skip(2);
    ada.send(&format!(r#"{{"cmd":"set","db":"contacts","table":"people","id":"2b7kq4mx","fields":{{"city":"Rye"}},"from":"{ines}"}}"#));
    ada.read();
    pinned(&kit, "stale");
}

#[test]
fn page_protocol_presence() {
    let (_dir, kit) = kit("presence");
    let mut ada = join(&kit, "ada", "tablet");
    open(&mut ada);
    // Not yet said who: there, without a name.
    let mut bo = kit.client("bo");
    bo.skip(1);
    open(&mut bo);
    ada.read();
    bo.send(r#"{"cmd":"who","user":"bo","host":"deckbox","speaks":2}"#);
    bo.read();
    bo.read();
    ada.read();
    ada.send(r#"{"cmd":"editing","db":"contacts","table":"people","id":"3hw9fz2c"}"#);
    ada.read();
    bo.read();
    ada.send(r#"{"cmd":"editing","db":"contacts"}"#);
    ada.read();
    bo.read();
    ada.leave();
    bo.read();
    pinned(&kit, "presence");
}

#[test]
fn page_protocol_disk() {
    let (dir, kit) = kit("disk");
    let people = dir.0.join("contacts/tables/people.csv");
    let from = first("3hw9fz2c");
    let mut ada = join(&kit, "ada", "tablet");
    open(&mut ada);
    // A tick sees the change, and the next, finding it still, reads it.
    let tick = || {
        kit.tool.tick();
        kit.tool.tick();
    };
    let edit = |a: &str, b: &str| {
        fs::write(&people, fs::read_to_string(&people).unwrap().replace(a, b)).unwrap();
    };
    kit.transcript.say("-- a city changed by hand");
    edit("Tomas Vey", "Tomas Vey-Hand");
    tick();
    for _ in 0..4 {
        ada.read();
    }
    ada.send(&city("Wells", &from));
    ada.read();
    kit.transcript.say("-- a file that doesn't fit");
    edit("450.00", "lots");
    tick();
    ada.read();
    // Nothing is written over it.
    ada.send(r#"{"cmd":"add","db":"contacts","table":"people","fields":{"name":"Pell Arden"}}"#);
    ada.read();
    assert!(fs::read_to_string(&people).unwrap().contains("lots"));
    kit.transcript.say("-- put right");
    edit("lots", "475.00");
    tick();
    for _ in 0..4 {
        ada.read();
    }
    assert!(ada.quiet(200));
    pinned(&kit, "disk");
    let log = git(&dir.0.join("contacts"), &["log", "-3", "--format=%s"]).unwrap();
    assert_eq!(log, "found on disk: people\nfound on disk: people\ncontacts: made\n");
    assert_eq!(git(&dir.0.join("contacts"), &["status", "--porcelain"]).unwrap(), "");
}

/// A record added with its line items: one commit, and the other client sent both tables. One
/// with a wrong item keeps nothing.
#[test]
fn a_record_is_added_with_its_line_items_through_a_server() {
    let dir = scratch("items");
    sample(&dir.0, "contacts");
    let run = serve(&dir.0);
    let mut ada = Remote::connect(&run.addr.to_string()).unwrap();
    ada.who("ada", "tablet", false).unwrap();
    ada.open("contacts").unwrap();
    let mut bo = Remote::connect(&run.addr.to_string()).unwrap();
    bo.who("bo", "deckbox", false).unwrap();
    bo.open("contacts").unwrap();
    let phones = bo.mirrors["contacts"].db.tables["phones"].rows.len();

    let got = ada
        .request(json!({"cmd": "add", "db": "contacts", "table": "people",
        "fields": {"name": "Pell Arden", "role": "actor"},
        "items": [
            {"table": "phones", "fields": {"number": "07700 900111", "kind": "mobile"}},
            {"table": "phones", "fields": {"number": "0117 496 0000", "kind": "home"}},
        ]}))
        .unwrap();
    let Reply::Done { text, id: Some(id), .. } = got else { panic!("{got:?}") };
    assert_eq!(text, "people: Pell Arden added, with 2 phones");
    let log = git(&dir.0.join("contacts"), &["log", "-2", "--format=%an|%s"]).unwrap();
    assert_eq!(log, "Ada Byron|people: Pell Arden added, with 2 phones\nTest Runner|contacts: made\n");

    bo.listen(Duration::from_millis(500)).unwrap();
    let db = &bo.mirrors["contacts"].db;
    assert_eq!(db.tables["people"].title(&id), "Pell Arden");
    assert_eq!(db.items_of("phones", &id).len(), 2);
    assert_eq!(db.tables["phones"].rows.len(), phones + 2);

    let got = ada
        .request(json!({"cmd": "add", "db": "contacts", "table": "people",
            "fields": {"name": "Bo Ree"},
            "items": [{"table": "phones", "fields": {"kind": "mobile"}}]}))
        .unwrap();
    let Reply::Refused { text, .. } = got else { panic!("{got:?}") };
    assert!(text.contains("phones 1, number: may not be empty"), "{text}");
    let got = ada.request(json!({"cmd": "add", "db": "contacts", "table": "people",
        "fields": {"name": "Bo Ree"}, "items": {"table": "phones"}}));
    assert!(format!("{got:?}").contains("items is a list"), "{got:?}");
    let log = git(&dir.0.join("contacts"), &["log", "-1", "--format=%s"]).unwrap();
    assert_eq!(log, "people: Pell Arden added, with 2 phones\n");
    run.stop();
}

/// The fault the watch is for: a change by hand, and a command before any tick.
#[test]
fn a_hand_edit_is_never_written_over() {
    let dir = scratch("hand");
    sample(&dir.0, "contacts");
    let run = serve(&dir.0);
    let mut r = Remote::connect(&run.addr.to_string()).unwrap();
    r.who("ada", "tablet", false).unwrap();
    r.open("contacts").unwrap();
    let people = dir.0.join("contacts/tables/people.csv");
    fs::write(&people, fs::read_to_string(&people).unwrap().replace("Tomas Vey", "Tomas Vey-Hand")).unwrap();
    // Another record's change, sent at once.
    let got = r
        .request(json!({"cmd": "set", "db": "contacts", "table": "people", "id": "2b7kq4mx", "fields": {"city": "Hove"}, "from": first("2b7kq4mx")}))
        .unwrap();
    assert!(matches!(got, Reply::Done { .. }), "{got:?}");
    assert!(fs::read_to_string(&people).unwrap().contains("Tomas Vey-Hand"));
    assert!(r.mirrors["contacts"].files["tables/people.csv"].contains("Tomas Vey-Hand"));
    let log = git(&dir.0.join("contacts"), &["log", "-2", "--format=%s"]).unwrap();
    assert_eq!(log, "people: Ines Marlow, city changed\nfound on disk: people\n");
    run.stop();
}

/// A database that didn't fit at start opens once it's put right.
#[test]
fn a_closed_database_opens_when_put_right() {
    let dir = scratch("reopen");
    sample(&dir.0, "contacts");
    let people = dir.0.join("contacts/tables/people.csv");
    let good = fs::read_to_string(&people).unwrap();
    fs::write(&people, good.replace("450.00", "lots")).unwrap();
    let run = serve(&dir.0);
    let mut r = Remote::connect(&run.addr.to_string()).unwrap();
    assert!(r.databases[0].closed.is_some());
    fs::write(&people, good).unwrap();
    // The server's own ticks, a second apart: two or three of them, longer on a busy disk.
    for _ in 0..40 {
        r.listen(Duration::from_millis(500)).unwrap();
        if r.databases[0].closed.is_none() {
            break;
        }
    }
    assert!(r.databases[0].closed.is_none(), "{:?}", r.databases);
    r.open("contacts").unwrap();
    run.stop();
}

/// A keep that git fails opens the database again at once, its own lock let go first.
#[test]
fn a_keep_that_git_fails_lets_go_of_the_database() {
    let dir = scratch("gitfails");
    sample(&dir.0, "contacts");
    let run = serve(&dir.0);
    let mut r = Remote::connect(&run.addr.to_string()).unwrap();
    r.who("ada", "tablet", false).unwrap();
    r.open("contacts").unwrap();
    fs::write(dir.0.join("contacts/.git/index.lock"), "").unwrap();
    let Reply::Refused { text, .. } = set(&mut r, "Bath", &first("3hw9fz2c")) else { panic!() };
    assert!(text.contains("the disk or git failing"), "{text}");
    r.listen(Duration::from_millis(300)).unwrap();
    // Still stuck on git, and says that, not that another debi has it.
    let why = r.databases[0].closed.clone().unwrap();
    assert!(why.contains("index.lock"), "{why}");
    run.stop();
}

/// A server of other versions: the client says so itself, and sends no change.
#[test]
fn a_client_outside_the_servers_versions_sends_no_change() {
    struct Later;
    impl Tool for Later {
        fn hello(&self, j: &mut web_serve::Joining) {
            j.admit(vec![
                r#"{"type":"server","version":5,"oldest":4,"host":"x","databases":[],"you":1}"#.into(),
            ]);
        }
        fn command(&self, _: web_serve::Id, data: &[u8]) -> Result<(), String> {
            panic!("sent: {}", String::from_utf8_lossy(data))
        }
        fn refusal(&self, why: &str) -> String {
            why.into()
        }
    }
    let kit = Kit::start(std::sync::Arc::new(Later), Clients::new(), 0);
    let mut r = Remote::connect(&kit.addr).unwrap();
    let why = "the server is version 5, back to 4, and this client 3: watching only";
    assert_eq!(r.watching.as_deref(), Some(why));
    let got = r.request(json!({"cmd": "set", "db": "contacts"})).unwrap();
    assert_eq!(got, Reply::Refused { text: why.into(), now: None });
    assert_eq!(r.send(json!({"cmd": "import"})).unwrap_err(), why);
}
