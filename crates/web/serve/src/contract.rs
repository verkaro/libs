//! The servers' contract proved on a fixture before any tool takes it (`RFC-serve-contract.md`,
//! "What proves it"): golden transcripts of two clients, through the kit.
//!
//! The fixture is a list of lines, addressed by place, as folio's cells are. Each line counts
//! its own versions from 1, as a cell might, so a place that moves is a real hazard: only the
//! structure's version catches it. Its protocol is plain words, a message a line, since the
//! crate knows no JSON:
//!
//! - `who USER HOST [SPEAKS] [watch]`
//! - `set PLACE VERSION STRUCTURE TEXT…`: a line rewritten
//! - `insert PLACE STRUCTURE TEXT…`: a line put in, moving those below it
//! - `undo`: your own last change taken back
//! - `editing [PLACE]`: what you're on, or nothing

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};

use as_localtime::Local;

use crate::kit::{Kit, KitClient, golden};
use crate::{By, Clients, Id, Joining, May, People, Tool, Versions, Who, stale, when};

/// Every change is at 10:02 on the day the tests are about.
const AT: Local = Local { year: 2026, month: 12, day: 1, hour: 10, min: 2, sec: 0 };

struct Line {
    id: u64,
    version: u64,
    text: String,
    wrote: Option<Who>,
}

/// One change of a client's own, to take back: the line, what it was, and its version after.
struct Undo {
    line: u64,
    before: String,
    after: u64,
}

struct State {
    people: People<()>,
    lines: Vec<Line>,
    next_id: u64,
    structure: u64,
    structure_by: Option<Who>,
    undo: HashMap<Who, Vec<Undo>>,
}

struct Lines {
    clients: Clients,
    state: Mutex<State>,
}

impl Lines {
    fn new(clients: Clients, team: &[&str]) -> Lines {
        let team: Vec<String> = team.iter().map(|s| s.to_string()).collect();
        let lines = ["first", "second"]
            .iter()
            .enumerate()
            .map(|(i, t)| Line { id: i as u64, version: 1, text: t.to_string(), wrote: None })
            .collect();
        let state = State {
            people: People::new(May::new(&team).unwrap(), Versions { version: 3, oldest: 2 }),
            lines,
            next_id: 2,
            structure: 1,
            structure_by: None,
            undo: HashMap::new(),
        };
        Lines { clients, state: Mutex::new(state) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn line(i: usize, l: &Line) -> String {
        format!("{i} v{} {:?}", l.version, l.text)
    }

    fn lines_msg(st: &State) -> String {
        let lines: Vec<String> = st.lines.iter().enumerate().map(|(i, l)| Self::line(i, l)).collect();
        format!("lines structure {}: {}", st.structure, lines.join(", "))
    }

    fn presence_msg(st: &State) -> String {
        let all: Vec<String> = st
            .people
            .present()
            .map(|p| {
                let who = p.who.map_or("-".to_string(), |w| w.to_string());
                let on = p.on.map_or(String::new(), |o| format!(" on {o}"));
                format!("{} {who} {}{on}", p.client, p.from)
            })
            .collect();
        format!("presence {}", all.join("; "))
    }

    /// A change made: everyone told, then the one that asked.
    fn changed(&self, st: &State, from: Id, text: &str) {
        self.clients.send(&Self::lines_msg(st));
        self.clients.send_to(from, &format!("done {text}"));
    }

    fn run(&self, from: Id, msg: &str) -> Result<(), String> {
        let mut st = self.lock();
        let st = &mut *st;
        let (cmd, rest) = msg.split_once(' ').unwrap_or((msg, ""));
        let num = |s: Option<&str>, what: &str| -> Result<u64, String> {
            s.and_then(|s| s.parse().ok()).ok_or(format!("{cmd} needs {what}"))
        };
        match cmd {
            "who" => {
                let w: Vec<&str> = rest.split(' ').collect();
                let who = Who::new(w.first().copied().unwrap_or(""), w.get(1).copied().unwrap_or(""))?;
                let speaks = w.get(2).and_then(|s| s.parse().ok());
                let watch = w.contains(&"watch");
                let text = st.people.who(from, who, speaks, watch)?;
                self.clients.send_to(from, &format!("done {text}"));
                Ok(())
            }
            "editing" => {
                let on = if rest.is_empty() { None } else { Some(rest.to_string()) };
                if st.people.on(from, on) {
                    self.clients.send(&Self::presence_msg(st));
                }
                Ok(())
            }
            "set" => {
                let by = st.people.may_change(from)?.clone();
                let mut w = rest.splitn(4, ' ');
                let place = num(w.next(), "a place")? as usize;
                let version = num(w.next(), "a version")?;
                let structure = num(w.next(), "the structure's version")?;
                let text = w.next().unwrap_or("").to_string();
                if structure != st.structure {
                    let by = st.structure_by.as_ref().map_or(By::Disk, By::Client);
                    return Err(stale("lines", by, &when(AT, AT), "set"));
                }
                let l = st.lines.get_mut(place).ok_or(format!("no line {place}"))?;
                if l.version != version {
                    let by = l.wrote.as_ref().map_or(By::Disk, By::Client);
                    let why = stale(&format!("line {place}"), by, &when(AT, AT), "set");
                    self.clients.send_to(from, &format!("refused {why}; now {}", Self::line(place, l)));
                    return Ok(());
                }
                let undo =
                    Undo { line: l.id, before: std::mem::replace(&mut l.text, text), after: version + 1 };
                l.version += 1;
                l.wrote = Some(by.clone());
                st.undo.entry(by).or_default().push(undo);
                self.changed(st, from, &format!("line {place} set"));
                Ok(())
            }
            "insert" => {
                let by = st.people.may_change(from)?.clone();
                let mut w = rest.splitn(3, ' ');
                let place = num(w.next(), "a place")? as usize;
                let structure = num(w.next(), "the structure's version")?;
                let text = w.next().unwrap_or("").to_string();
                if structure != st.structure {
                    let by = st.structure_by.as_ref().map_or(By::Disk, By::Client);
                    return Err(stale("lines", by, &when(AT, AT), "insert"));
                }
                if place > st.lines.len() {
                    return Err(format!("no place {place}"));
                }
                st.lines.insert(place, Line { id: st.next_id, version: 1, text, wrote: Some(by.clone()) });
                st.next_id += 1;
                st.structure += 1;
                st.structure_by = Some(by);
                self.changed(st, from, &format!("line {place} put in"));
                Ok(())
            }
            "undo" => {
                let by = st.people.may_change(from)?.clone();
                let u = st.undo.get(&by).and_then(|u| u.last()).ok_or("nothing of yours to undo")?;
                let place = st.lines.iter().position(|l| l.id == u.line).ok_or("that line has gone")?;
                let l = &mut st.lines[place];
                if l.version != u.after {
                    let by = l.wrote.as_ref().map_or(By::Disk, By::Client);
                    return Err(stale(&format!("line {place}"), by, &when(AT, AT), "undo"));
                }
                let u = st.undo.get_mut(&by).and_then(Vec::pop).expect("looked at above");
                l.text = u.before;
                l.version += 1;
                l.wrote = Some(by);
                self.changed(st, from, &format!("line {place} taken back"));
                Ok(())
            }
            other => Err(format!("{other} isn't a command")),
        }
    }
}

impl Tool for Lines {
    fn hello(&self, joining: &mut Joining) {
        let mut st = self.lock();
        st.people.join(joining);
        let v = st.people.versions();
        let first = format!("server version {} oldest {} host box you {}", v.version, v.oldest, joining.id());
        joining.admit(vec![first, Self::lines_msg(&st)]);
    }

    fn command(&self, from: Id, data: &[u8]) -> Result<(), String> {
        self.run(from, &String::from_utf8_lossy(data))
    }

    fn refusal(&self, why: &str) -> String {
        format!("refused {why}")
    }

    fn left(&self, id: Id) {
        let mut st = self.lock();
        if st.people.left(id) {
            self.clients.send(&Self::presence_msg(&st));
        }
    }
}

fn start(team: &[&str]) -> Kit<Lines> {
    let clients = Clients::new();
    Kit::start(Arc::new(Lines::new(clients.clone(), team)), clients, 0)
}

/// A client connected, its first two messages read past, and who it is said.
fn joined(kit: &Kit<Lines>, name: &str, host: &str) -> KitClient {
    let mut c = kit.client(name);
    c.skip(2);
    c.send(&format!("who {name} {host} 3"));
    c.read();
    c
}

fn check(kit: &Kit<Lines>, name: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("testdata/contract/{name}.txt"));
    golden(&path, &kit.transcript.text());
}

#[test]
fn a_watchers_change_is_refused() {
    let kit = start(&["ada", "bo"]);
    let mut ada = kit.client("ada");
    ada.read();
    ada.read();
    let mut zed = kit.client("zed");
    zed.skip(2);
    zed.send("set 0 1 1 mine");
    zed.read();
    zed.send("who zed laptop 3");
    zed.read();
    zed.send("set 0 1 1 mine");
    zed.read();
    zed.send("who bo laptop 3");
    zed.read();
    assert!(ada.quiet(100), "nothing changed, so ada heard nothing");
    ada.send("who ada tablet 3 watch");
    ada.read();
    ada.send("set 0 1 1 mine");
    ada.read();
    check(&kit, "watcher");
}

#[test]
fn a_stale_change_is_refused_with_who_and_now() {
    let kit = start(&["ada", "bo"]);
    let mut ada = joined(&kit, "ada", "tablet");
    let mut bo = joined(&kit, "bo", "deckbox");
    bo.send("set 0 1 1 bo's");
    bo.read();
    bo.read();
    ada.read();
    ada.send("set 0 1 1 ada's");
    ada.read();
    assert!(bo.quiet(100), "nothing written, so bo heard nothing");
    check(&kit, "stale");
}

#[test]
fn a_change_by_place_is_refused_after_the_structure_changed() {
    let kit = start(&["ada", "bo"]);
    let mut ada = joined(&kit, "ada", "tablet");
    let mut bo = joined(&kit, "bo", "deckbox");
    // bo means "second", at 1, version 1. ada puts a line in above it: 1 is now "first", also
    // version 1, which bo's change would overwrite but for the structure's version.
    ada.send("insert 0 1 new");
    ada.read();
    ada.read();
    bo.read();
    bo.send("set 1 1 1 bo's");
    bo.read();
    bo.send("insert 0 1 another");
    bo.read();
    check(&kit, "place");
}

#[test]
fn undo_is_your_own() {
    let kit = start(&["ada", "bo"]);
    let mut ada = joined(&kit, "ada", "tablet");
    let mut bo = joined(&kit, "bo", "deckbox");
    ada.send("set 0 1 1 ada's");
    ada.read();
    ada.read();
    bo.skip(1);
    ada.send("undo");
    ada.read();
    ada.read();
    bo.skip(1);
    ada.send("set 0 3 1 ada again");
    ada.read();
    ada.read();
    bo.skip(1);
    bo.send("set 0 4 1 bo's");
    bo.read();
    bo.read();
    ada.read();
    ada.send("undo");
    ada.read();
    bo.send("undo");
    bo.read();
    bo.read();
    ada.read();
    bo.send("undo");
    bo.read();
    check(&kit, "undo");
}

#[test]
fn a_client_outside_the_versions_watches() {
    let kit = start(&[]);
    let mut old = kit.client("old");
    old.read();
    old.skip(1);
    old.send("who old box 1");
    old.read();
    old.send("set 0 1 1 mine");
    old.read();
    let mut new = kit.client("new");
    new.skip(2);
    new.send("who new box 4");
    new.read();
    new.send("insert 0 1 mine");
    new.read();
    let mut bare = kit.client("bare");
    bare.skip(2);
    bare.send("who bare box");
    bare.read();
    bare.send("set 0 1 1 mine");
    bare.read();
    check(&kit, "versions");
}

#[test]
fn presence_comes_and_goes() {
    let kit = start(&["ada", "bo"]);
    let ada = joined(&kit, "ada", "tablet");
    let mut bo = joined(&kit, "bo", "deckbox");
    ada.send("editing 0");
    bo.read();
    ada.leave();
    bo.read();
    bo.send("editing");
    assert!(bo.quiet(100), "nothing was on: nothing to say");
    check(&kit, "presence");
}
