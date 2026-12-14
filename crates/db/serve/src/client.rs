//! The client's half: a connection to `debi serve`, and a copy of each database it opens, kept
//! up to date from what the server sends. The command line's way to a server now, the panel's
//! later.

use std::collections::BTreeMap;
use std::time::Duration;

use db_core::db::Files;
use db_core::{Database, Engine, Id};
use serde_json::{Value, json};
use web_serve::Versions;
use web_ws::client::{self, Msg};

use crate::{VERSION, wire};

/// How long a client waits for the server's answer: a keep that pushes can take a while.
const WAIT: Duration = Duration::from_secs(60);

/// The commands that change something: a client outside the server's versions sends none.
const CHANGES: [&str; 11] =
    ["add", "set", "remove", "restore", "import", "view", "team", "remote", "push", "pull", "new"];

/// A database the server has, as it said on connecting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub home: Option<String>,
    pub read_only: Option<String>,
    pub closed: Option<String>,
    pub tables: u64,
}

/// Someone with the database open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Present {
    pub client: u64,
    /// Who they said they are; none if they haven't.
    pub user: Option<String>,
    pub host: Option<String>,
    pub from: String,
    /// Their name on this database's team.
    pub name: Option<String>,
    /// The record they're on: its table and id.
    pub editing: Option<(String, Id)>,
}

/// A database's copy, kept as the server sends it.
pub struct Mirror {
    pub files: Files,
    pub db: Database,
    pub engine: Engine,
    pub head: String,
    pub url: Option<String>,
    pub push: String,
    pub unpushed: Option<u64>,
    pub said: String,
    pub presence: Vec<Present>,
}

/// The server's one answer to a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Done {
        text: String,
        id: Option<Id>,
        notes: Vec<String>,
    },
    /// `now` is the thing's version now when a change from an older one was refused, and the
    /// thing is still there.
    Refused {
        text: String,
        now: Option<String>,
    },
    Log(Vec<db_store::Entry>),
}

pub struct Remote {
    r: client::Reader,
    w: client::Writer,
    pub host: String,
    /// This client's own number, as the server gave it.
    pub you: u64,
    pub databases: Vec<Listed>,
    pub mirrors: BTreeMap<String, Mirror>,
    /// Why this client only watches, when the server's versions don't take in its own: said
    /// before anything is sent (the contract's 9).
    pub watching: Option<String>,
    /// Whether the server holds the contract, and so is told `who`.
    contract: bool,
}

impl Remote {
    /// Connected to the server at `addr`, and told what it has.
    pub fn connect(addr: &str) -> Result<Remote, String> {
        let (r, w) = client::connect(addr, "/ws").map_err(|e| format!("debi serve at {addr}: {e}"))?;
        r.set_read_timeout(Some(WAIT)).map_err(|e| e.to_string())?;
        let mut me = Remote {
            r,
            w,
            host: String::new(),
            you: 0,
            databases: Vec::new(),
            mirrors: BTreeMap::new(),
            watching: None,
            contract: false,
        };
        let first = me.next()?;
        if first["type"] != "server" {
            return Err(format!("debi serve at {addr} said something else first"));
        }
        let number = |k: &str| first[k].as_u64().map(|n| u32::try_from(n).unwrap_or(u32::MAX));
        let version = number("version").unwrap_or(0);
        // A server from before the contract serves only its own version.
        let oldest = number("oldest");
        me.contract = oldest.is_some();
        me.watching = Versions { version, oldest: oldest.unwrap_or(version) }.check(VERSION).err();
        me.absorb(&first)?;
        Ok(me)
    }

    /// Says who this is, once, before changing anything: `speaks` is this debi's version, and
    /// `watch` asks only to watch. The server's words back.
    pub fn who(&mut self, user: &str, host: &str, watch: bool) -> Result<String, String> {
        if !self.contract {
            return Ok(self.watching.clone().unwrap_or_default());
        }
        let cmd = json!({"cmd": "who", "user": user, "host": host, "speaks": VERSION, "watch": watch});
        match self.request(cmd)? {
            Reply::Done { text, .. } => Ok(text),
            Reply::Refused { text, .. } => Err(text),
            Reply::Log(_) => Err("the server answered who with a log".into()),
        }
    }

    /// Why `cmd` isn't to be sent, if it isn't.
    fn held(&self, cmd: &Value) -> Option<String> {
        let name = cmd["cmd"].as_str().unwrap_or("");
        self.watching.clone().filter(|_| CHANGES.contains(&name))
    }

    fn next(&mut self) -> Result<Value, String> {
        loop {
            match self.r.read().map_err(|e| format!("the server: {e}"))? {
                Msg::Text(t) => {
                    return serde_json::from_str(&t)
                        .map_err(|e| format!("the server sent what isn't JSON: {e}"));
                }
                Msg::Binary(_) => continue,
            }
        }
    }

    /// A message taken in: true if it was the answer to a command.
    fn absorb(&mut self, v: &Value) -> Result<Option<Reply>, String> {
        let s = |k: &str| v[k].as_str().map(String::from);
        match v["type"].as_str().unwrap_or("") {
            "server" => {
                self.host = s("host").unwrap_or_default();
                if let Some(y) = v["you"].as_u64() {
                    self.you = y;
                }
                self.databases = v["databases"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .map(|d| Listed {
                                name: d["name"].as_str().unwrap_or("").into(),
                                home: d["home"].as_str().map(String::from),
                                read_only: d["readOnly"].as_str().map(String::from),
                                closed: d["closed"].as_str().map(String::from),
                                tables: d["tables"].as_u64().unwrap_or(0),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            }
            "files" => {
                let db = s("db").unwrap_or_default();
                let mut files = if v["whole"] == true {
                    Files::new()
                } else {
                    self.mirrors.get(&db).map(|m| m.files.clone()).ok_or("files for a database not open")?
                };
                for (p, t) in v["files"].as_object().into_iter().flatten() {
                    match t.as_str() {
                        Some(t) => files.insert(p.clone(), t.into()),
                        None => files.remove(p),
                    };
                }
                let d = Database::load(&files).map_err(|m| {
                    let s: Vec<String> = m.iter().map(|x| x.to_string()).collect();
                    format!("the server sent {db} as files that don't fit: {}", s.join("; "))
                })?;
                let engine = Engine::load(&d)?;
                let head = s("head").unwrap_or_default();
                match self.mirrors.get_mut(&db) {
                    Some(m) => {
                        m.files = files;
                        m.db = d;
                        m.engine = engine;
                        m.head = head;
                    }
                    None => {
                        self.mirrors.insert(
                            db,
                            Mirror {
                                files,
                                db: d,
                                engine,
                                head,
                                url: None,
                                push: "asked".into(),
                                unpushed: None,
                                said: String::new(),
                                presence: Vec::new(),
                            },
                        );
                    }
                }
            }
            "remote" => {
                if let Some(m) = self.mirrors.get_mut(v["db"].as_str().unwrap_or("")) {
                    m.url = s("url");
                    m.push = s("push").unwrap_or_default();
                    m.unpushed = v["unpushed"].as_u64();
                    m.said = s("said").unwrap_or_default();
                }
            }
            "presence" => {
                if let Some(m) = self.mirrors.get_mut(v["db"].as_str().unwrap_or("")) {
                    m.presence = v["clients"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .map(|c| Present {
                            client: c["client"].as_u64().unwrap_or(0),
                            user: c["user"].as_str().map(String::from),
                            host: c["host"].as_str().map(String::from),
                            from: c["from"].as_str().unwrap_or("").into(),
                            name: c["name"].as_str().map(String::from),
                            editing: c["editing"]["table"]
                                .as_str()
                                .zip(c["editing"]["id"].as_str().and_then(|i| Id::parse(i).ok()))
                                .map(|(t, i)| (t.to_string(), i)),
                        })
                        .collect();
                }
            }
            "done" => {
                return Ok(Some(Reply::Done {
                    text: s("text").unwrap_or_default(),
                    id: v["id"].as_str().and_then(|i| Id::parse(i).ok()),
                    notes: v["notes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|n| n.as_str().map(String::from))
                        .collect(),
                }));
            }
            "refused" => {
                let now = v["now"]["version"].as_str().map(String::from);
                return Ok(Some(Reply::Refused { text: s("text").unwrap_or_default(), now }));
            }
            "log" => {
                let e = v["entries"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|e| db_store::Entry {
                        commit: e["commit"].as_str().unwrap_or("").into(),
                        when: e["when"].as_str().unwrap_or("").into(),
                        who: e["who"].as_str().unwrap_or("").into(),
                        message: e["message"].as_str().unwrap_or("").into(),
                    })
                    .collect();
                return Ok(Some(Reply::Log(e)));
            }
            _ => {}
        }
        Ok(None)
    }

    /// Sends a command and takes in what comes, until its answer.
    pub fn request(&mut self, cmd: Value) -> Result<Reply, String> {
        if let Some(text) = self.held(&cmd) {
            return Ok(Reply::Refused { text, now: None });
        }
        self.send(cmd)?;
        loop {
            let v = self.next()?;
            if let Some(r) = self.absorb(&v)? {
                return Ok(r);
            }
        }
    }

    /// Sends a command that has no answer of its own (`editing`).
    pub fn send(&mut self, cmd: Value) -> Result<(), String> {
        if let Some(why) = self.held(&cmd) {
            return Err(why);
        }
        self.w.send_text(&wire(cmd)).map_err(|e| format!("the server: {e}"))
    }

    /// Takes in whatever the server sends, up to `wait`: for a client that listens.
    pub fn listen(&mut self, wait: Duration) -> Result<Vec<Value>, String> {
        self.r.set_read_timeout(Some(wait)).map_err(|e| e.to_string())?;
        let mut got = Vec::new();
        loop {
            match self.r.read() {
                Ok(Msg::Text(t)) => {
                    let v: Value = serde_json::from_str(&t).map_err(|e| e.to_string())?;
                    self.absorb(&v)?;
                    got.push(v);
                }
                Ok(Msg::Binary(_)) => {}
                Err(e)
                    if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
                {
                    break;
                }
                Err(e) => return Err(format!("the server: {e}")),
            }
        }
        self.r.set_read_timeout(Some(WAIT)).map_err(|e| e.to_string())?;
        Ok(got)
    }

    /// `db` opened: its copy here, its remote, who's in it.
    pub fn open(&mut self, db: &str) -> Result<&Mirror, String> {
        match self.request(json!({"cmd": "open", "db": db}))? {
            Reply::Done { .. } => self.mirrors.get(db).ok_or_else(|| format!("{db} opened and nothing came")),
            Reply::Refused { text, .. } => Err(text),
            Reply::Log(_) => Err("the server answered open with a log".into()),
        }
    }

    pub fn close(&self) {
        self.w.close();
    }
}
