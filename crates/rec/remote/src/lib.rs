//! Both sides of the engine's socket, in protocol 5 (`docs/engine-protocol.md`): the engine's
//! (`listen`, `serve`) and a client's ([`Client`], and [`status`] and [`stop_engine`] for
//! `dexter`). So the engine (JACK, disk, transport) runs as a process of its own, and its
//! clients (the deck server, terminal decks, scripts) can come and go, or crash, during a take
//! while the recording carries on.
//!
//! The engine serves up to [`rec_protocol::MAX_CLIENTS`] at once, each with its own peaks. A client that
//! subscribes is pushed the state, the log and the take list; the others ask.
//!
//! Moved in from Dexter's `crates/remote` on 2026-12-31 (`VENDORED.md`). Most of its tests are in
//! Dexter still, `crates/sim/tests/remote`, since they play on Dexter's whole simulated engine; what's
//! tested here is on a stand-in engine. `docs/…` is Dexter's.

use std::fs;
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread;
use std::time::{Duration, Instant};

mod client;
pub use client::{Client, ENGINE_DOWN, status, stop_engine};

use core_time::Local;
use rec_protocol::{
    ClientId, Command, Control, Engine, Hello, ImportRequest, LOG_BACKLOG, LogLine, Message, Mode, NO_CLIENT,
    Refusal, Request, Role, Status, TakeInfo, VERSION,
};

#[derive(Debug)]
pub struct Listening {
    pub listener: UnixListener,
    /// Held (flock) for the engine's lifetime; released however the process ends.
    _lock: fs::File,
}

/// Makes the engine's socket at path. It refuses if another engine is already running there,
/// and replaces a socket left behind by one that died.
///
/// It never connects to see: a running engine takes any connection as a new client, and drops
/// its deck server. Instead an engine holds an flock on `<path>.lock`, which also stops two
/// starting at once from both taking the socket; and anything listening at the path, lock or
/// not, shows in /proc/net/unix.
pub fn listen(path: &Path) -> io::Result<Listening> {
    let busy = || {
        io::Error::new(
            io::ErrorKind::AddrInUse,
            format!("another dexter-engine is already running ({})", path.display()),
        )
    };
    let lock_path = {
        let mut p = path.as_os_str().to_owned();
        p.push(".lock");
        std::path::PathBuf::from(p)
    };
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", lock_path.display())))?;
    if lock.try_lock().is_err() {
        return Err(busy());
    }
    match listening_at(path) {
        Some(true) => return Err(busy()),
        Some(false) => {}
        // Without /proc/net/unix, the old way: a connection answered means an engine.
        None if UnixStream::connect(path).is_ok() => return Err(busy()),
        None => {}
    }
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => fs::remove_file(path)?,
        Ok(_) => {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("{} is there and isn't a socket; not touching it", path.display()),
            ));
        }
        Err(_) => {}
    }
    let listener =
        UnixListener::bind(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(Listening { listener, _lock: lock })
}

/// Whether something listens at path, seen without connecting (a connection would
/// take it over from its deck server). False where /proc/net/unix can't be read.
pub fn engine_listening(path: &Path) -> bool {
    listening_at(path).unwrap_or(false)
}

/// Whether some process listens on a unix socket at path, from /proc/net/unix (None if it
/// can't be read). A path there is as it was bound: absolute, or relative to that process.
fn listening_at(path: &Path) -> Option<bool> {
    let table = fs::read_to_string("/proc/net/unix").ok()?;
    let given = path.to_string_lossy().into_owned();
    let absolute = std::path::absolute(path).ok().map(|p| p.to_string_lossy().into_owned());
    let canonical = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map_or_else(|| std::env::current_dir().ok(), |d| d.canonicalize().ok())
        .zip(path.file_name())
        .map(|(d, f)| d.join(f).to_string_lossy().into_owned());
    // A relative path in the table was bound from some other directory, which it doesn't say:
    // it can only be ours if there's a socket file here.
    let socket_here = fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket());
    const ACCEPTING: u32 = 0x0001_0000; // __SO_ACCEPTCON: a listening socket
    Some(table.lines().skip(1).any(|l| {
        let f: Vec<&str> = l.split_whitespace().collect();
        let listening =
            f.get(3).and_then(|x| u32::from_str_radix(x, 16).ok()).is_some_and(|fl| fl & ACCEPTING != 0);
        let Some(p) = f.get(7) else { return false };
        let same = if p.starts_with('/') {
            Some(p.to_string()) == absolute || Some(p.to_string()) == canonical
        } else {
            socket_here && (*p == given || path.file_name().is_some_and(|n| n.to_string_lossy() == *p))
        };
        listening && same
    }))
}

/// How long a client may leave what it's sent unread before it's disconnected.
const WRITE_TIMEOUT: Duration = Duration::from_secs(2);
/// While only the current take's length grows, the take list is pushed at most this often.
const TAKES_EVERY: Duration = Duration::from_millis(500);

/// What `restart_engine` leaves in serve's restart: run again, and measure the loopback afresh too.
pub const RESTART: u8 = 1;
pub const RESTART_MEASURING: u8 = 2;

/// Answers clients on l until stop is set. `about` is what the status says of the engine; the
/// mode and the clients are filled in. A `stop_engine` request sets stop.
pub fn serve(
    l: UnixListener,
    engine: Arc<dyn Engine>,
    mut hello: Hello,
    about: Status,
    stop: Arc<AtomicBool>,
    restart: Arc<AtomicU8>,
) -> io::Result<()> {
    hello.protocol = VERSION;
    let startup = startup_warnings(engine.as_ref());
    hello.warnings = startup.iter().map(|(_, l)| l.text.clone()).collect();
    let startup = startup.into();
    let shared = Arc::new(Shared {
        engine,
        hello,
        about,
        stop: stop.clone(),
        restart,
        talker: Mutex::new(None),
        startup,
    });
    let conns: Arc<Mutex<Vec<Weak<Conn>>>> = Arc::default();
    l.set_nonblocking(true)?;
    let result = loop {
        if stop.load(Ordering::Relaxed) {
            break Ok(());
        }
        if !readable(&l, 200) {
            continue;
        }
        let stream = match l.accept() {
            Ok((s, _)) => s,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => continue,
            Err(e) => break Err(e),
        };
        stream.set_nonblocking(false)?;
        stream.set_write_timeout(Some(WRITE_TIMEOUT))?;
        let (shared, conns) = (shared.clone(), conns.clone());
        thread::spawn(move || serve_conn(stream, &shared, &conns));
    };
    // Closing every connection ends its threads.
    for c in conns.lock().unwrap_or_else(|e| e.into_inner()).drain(..).filter_map(|c| c.upgrade()) {
        let w = c.w.lock().unwrap_or_else(|e| e.into_inner());
        c.close_with(&w);
    }
    result
}

/// What every connection shares.
struct Shared {
    engine: Arc<dyn Engine>,
    hello: Hello,
    about: Status,
    stop: Arc<AtomicBool>,
    /// Set with stop by `restart_engine`: the engine runs itself again once it has ended.
    restart: Arc<AtomicU8>,
    /// The client that last switched TALK on, while it's on: it lets it go when it goes.
    talker: Mutex<Option<ClientId>>,
    /// The start's warnings ([`startup_warnings`]).
    startup: Arc<[(u64, LogLine)]>,
}

/// What the engine warned of before it served, each with its number in the log: that a track
/// records nothing, say. A client gets these however many lines have followed, so they're kept
/// here, past the log's own dropping of its oldest. An engine that restarts runs itself afresh,
/// with its own. Warnings from once it's serving are only in the log's lines.
fn startup_warnings(engine: &dyn Engine) -> Vec<(u64, LogLine)> {
    let (lines, last) = engine.log_since(0);
    // The lines kept are the latest, with no gaps: they end at `last`.
    let first = last + 1 - lines.len() as u64;
    (first..).zip(lines).filter(|(_, l)| l.warn).collect()
}

/// One client's connection.
struct Conn {
    id: ClientId,
    /// Lines to the client, from the reader and the pusher. A failed write closes the stream.
    w: Mutex<UnixStream>,
    /// Who it said it is.
    role: Mutex<Option<Role>>,
    /// Pushes a second; 0 for none.
    hz: AtomicU32,
    closed: AtomicBool,
}

impl Conn {
    fn send(&self, m: &Message) -> bool {
        let mut w = self.w.lock().unwrap_or_else(|e| e.into_inner());
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        let ok = w.write_all(m.line().as_bytes()).is_ok();
        if !ok {
            self.close_with(&w);
        }
        ok
    }

    fn close_with(&self, w: &UnixStream) {
        self.closed.store(true, Ordering::Relaxed);
        let _ = w.shutdown(std::net::Shutdown::Both);
    }
}

/// Serves one connection until it ends.
fn serve_conn(stream: UnixStream, sh: &Shared, conns: &Mutex<Vec<Weak<Conn>>>) {
    let Ok(w) = stream.try_clone() else { return };
    let id = match sh.engine.connect(Role::Script) {
        Ok(id) => id,
        Err(e) => {
            let mut w = w;
            let _ = w.write_all(Message { err: Some(e), ..Message::default() }.line().as_bytes());
            return;
        }
    };
    let cn = Arc::new(Conn {
        id,
        w: Mutex::new(w),
        role: Mutex::new(None),
        hz: AtomicU32::new(0),
        closed: AtomicBool::new(false),
    });
    {
        let mut c = conns.lock().unwrap_or_else(|e| e.into_inner());
        c.retain(|c| c.strong_count() > 0);
        c.push(Arc::downgrade(&cn));
    }
    let hello = serde_json::to_string(&sh.hello).expect("a hello encodes") + "\n";
    if cn.w.lock().unwrap_or_else(|e| e.into_inner()).write_all(hello.as_bytes()).is_ok() {
        read_requests(stream, &cn, sh);
    }
    {
        let w = cn.w.lock().unwrap_or_else(|e| e.into_inner());
        cn.close_with(&w);
    }
    sh.engine.disconnect(id);
    let role = *cn.role.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(role) = role {
        sh.engine.note(&format!("{} disconnected", role.name()));
    }
    // TALK left on by a client that's gone: let go, as a page that drops off lets it go.
    let talking = {
        let mut t = sh.talker.lock().unwrap_or_else(|e| e.into_inner());
        *t == Some(id) && t.take().is_some()
    };
    if talking && sh.engine.command(Command::Talk { on: false }).is_ok() {
        let who = role.map_or("a client", |r| r.name());
        sh.engine.note(&format!("TALK let go: {who} that switched it on disconnected"));
    }
}

/// Reads and answers requests until the connection ends.
fn read_requests(stream: UnixStream, cn: &Arc<Conn>, sh: &Shared) {
    let mut r = BufReader::new(stream);
    let mut line = String::new();
    let mut pusher: Option<thread::JoinHandle<()>> = None;
    loop {
        line.clear();
        match r.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        if line.trim().is_empty() {
            continue;
        }
        let (re, req) = Request::decode(&line);
        let mut m = Message { re, ..Message::default() };
        match req {
            Err(e) => match extra(&line).and_then(|v| sh.engine.extra(cn.id, &v)) {
                Some(Ok(None)) => m.ok = true,
                Some(Ok(answer)) => m.extra = answer,
                Some(Err(e)) => m.err = Some(e),
                None => m.err = Some(e),
            },
            Ok(Request::Command(c)) => {
                let talk = if let Command::Talk { on } = c { Some(on) } else { None };
                match sh.engine.command(c) {
                    Ok(()) => {
                        m.ok = true;
                        if let Some(on) = talk {
                            *sh.talker.lock().unwrap_or_else(|e| e.into_inner()) = on.then_some(cn.id);
                        }
                    }
                    Err(e) => m.err = Some(e),
                }
            }
            Ok(Request::Patch(p)) => match sh.engine.patch(cn.id, p) {
                Ok(matrix) => m.patch = Some(matrix),
                Err(e) => m.err = Some(e),
            },
            Ok(Request::Takes(t)) => match sh.engine.take_op(t) {
                Ok(f) => m.take_files = Some(f),
                Err(e) => m.err = Some(e),
            },
            Ok(Request::Control(c)) => match c {
                Control::Hello { role } => {
                    sh.engine.set_role(cn.id, role);
                    let was = cn.role.lock().unwrap_or_else(|e| e.into_inner()).replace(role);
                    if was.is_none() {
                        sh.engine.note(&format!("{} connected", role.name()));
                    }
                    m.ok = true;
                }
                Control::Mixes => match sh.engine.mixes() {
                    Ok(x) => m.mixes = Some(x),
                    Err(e) => m.err = Some(e),
                },
                Control::Interface => match sh.engine.interface() {
                    Ok(x) => m.interface = Some(x),
                    Err(e) => m.err = Some(e),
                },
                Control::InterfaceSave { captures, clock, prints } => {
                    match sh.engine.interface_save(captures, clock, prints) {
                        Ok(()) => m.ok = true,
                        Err(e) => m.err = Some(e),
                    }
                }
                Control::SurfaceTrack { track, mix, input, open } => {
                    match sh
                        .engine
                        .surface_track(cn.id, rec_protocol::SurfaceFocus { track, mix, input, open })
                    {
                        Ok(()) => m.ok = true,
                        Err(e) => m.err = Some(e),
                    }
                }
                Control::Subscribe { hz } => {
                    cn.hz.store(hz.min(100), Ordering::Relaxed);
                    m.ok = true;
                }
                Control::State => m.state = Some(sh.engine.state(cn.id)),
                Control::Takes => m.takes = Some(sh.engine.takes()),
                Control::Status => m.status = Some(status_of(sh)),
                Control::Rig => m.rig = Some(sh.engine.rig()),
                Control::Export { take } => match sh.engine.export(take) {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::ExportStop => match sh.engine.export_stop() {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::Hold { track } => match sh.engine.hold(track) {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::Project => match sh.engine.project() {
                    Ok(p) => m.project = Some(p),
                    Err(e) => m.err = Some(e),
                },
                Control::ProjectSet { set } => match sh.engine.project_set(set) {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::SetWind { wind } => match sh.engine.set_wind(wind) {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::Inputs => match sh.engine.inputs() {
                    Ok(i) => m.inputs = Some(i),
                    Err(e) => m.err = Some(e),
                },
                Control::Tracks => match sh.engine.tracks() {
                    Ok(t) => m.track_list = Some(t),
                    Err(e) => m.err = Some(e),
                },
                Control::TracksSet { tracks } => match sh.engine.tracks_set(tracks) {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::Import { files, names, track, new_take } => {
                    match sh.engine.import(ImportRequest { files, names, track, new_take }) {
                        Ok(()) => m.ok = true,
                        Err(e) => m.err = Some(e),
                    }
                }
                Control::ImportStop => match sh.engine.import_stop() {
                    Ok(()) => m.ok = true,
                    Err(e) => m.err = Some(e),
                },
                Control::RestartEngine { measure } => {
                    let st = sh.engine.state(NO_CLIENT);
                    if st.mode != Mode::Stop {
                        m.err = Some(Refusal::Rolling);
                    } else if st.export.is_some() {
                        m.err = Some(Refusal::Exporting);
                    } else {
                        sh.engine.note("restarting, as a client asked");
                        sh.restart
                            .store(if measure { RESTART_MEASURING } else { RESTART }, Ordering::Relaxed);
                        sh.stop.store(true, Ordering::Relaxed);
                        m.ok = true;
                    }
                }
                Control::StopEngine { force } => {
                    let st = status_of(sh);
                    if st.mode == Mode::Rec && !force {
                        m.err = Some(Refusal::Recording);
                    } else {
                        sh.engine.note("stopping, as a client asked");
                        sh.stop.store(true, Ordering::Relaxed);
                        m.status = Some(st);
                    }
                }
            },
        }
        if !cn.send(&m) {
            break;
        }
        // Pushes start once the subscribe is answered, so its response comes first.
        if pusher.is_none() && cn.hz.load(Ordering::Relaxed) > 0 {
            let (cn, engine, startup) = (cn.clone(), sh.engine.clone(), sh.startup.clone());
            pusher = Some(thread::spawn(move || push(&cn, engine.as_ref(), &startup)));
        }
    }
    {
        let w = cn.w.lock().unwrap_or_else(|e| e.into_inner());
        cn.close_with(&w);
    }
    if let Some(p) = pusher {
        let _ = p.join();
    }
}

/// A line that isn't one of the protocol's requests, as [`Engine::extra`] is asked it: an object with an
/// `op`, its `id` taken off.
fn extra(line: &str) -> Option<serde_json::Value> {
    let mut v: serde_json::Value = serde_json::from_str(line).ok()?;
    let m = v.as_object_mut()?;
    m.remove("id");
    m.get("op")?.is_string().then_some(v)
}

fn status_of(sh: &Shared) -> Status {
    let s = sh.engine.state(NO_CLIENT);
    Status { mode: s.mode, clients: s.clients, ..sh.about.clone() }
}

/// Pushes to a subscribed client until its connection closes: first the start's warnings,
/// then the log's latest lines and its new ones, the take list when it changes, and the state,
/// hz times a second.
fn push(cn: &Conn, engine: &dyn Engine, startup: &[(u64, LogLine)]) {
    let mut cursor = engine.log_since(u64::MAX).1.saturating_sub(LOG_BACKLOG);
    // Those the latest lines won't bring: the others come among them, once, in their place.
    for (_, l) in startup.iter().filter(|(n, _)| *n <= cursor) {
        if !cn.send(&Message { log: Some(l.clone()), ..Message::default() }) {
            return;
        }
    }
    let mut takes: Vec<TakeInfo> = Vec::new();
    let mut takes_at: Option<Instant> = None;
    let mut next = Instant::now();
    while !cn.closed.load(Ordering::Relaxed) {
        let hz = cn.hz.load(Ordering::Relaxed);
        if hz == 0 {
            thread::sleep(Duration::from_millis(20));
            next = Instant::now();
            continue;
        }
        let now = Instant::now();
        if now < next {
            thread::sleep((next - now).min(Duration::from_millis(20)));
            continue;
        }
        next += Duration::from_secs(1) / hz;
        if next < now {
            next = now; // ticks that couldn't be kept are dropped, not bunched
        }
        let (lines, last) = engine.log_since(cursor);
        cursor = last;
        for l in lines {
            if !cn.send(&Message { log: Some(l), ..Message::default() }) {
                return;
            }
        }
        let t = engine.takes();
        if t != takes {
            let same_takes = t.len() == takes.len()
                && t.iter().zip(&takes).all(|(a, b)| (a.id, a.marks) == (b.id, b.marks));
            let due = takes_at.is_none_or(|at| at.elapsed() >= TAKES_EVERY);
            if !same_takes || due {
                if !cn.send(&Message { takes: Some(t.clone()), ..Message::default() }) {
                    return;
                }
                (takes, takes_at) = (t, Some(Instant::now()));
            }
        }
        if !cn.send(&Message { state: Some(engine.state(cn.id)), ..Message::default() }) {
            return;
        }
    }
}

/// Waits up to ms for a connection to accept.
fn readable(l: &UnixListener, ms: i32) -> bool {
    let mut fds = libc::pollfd { fd: l.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    // SAFETY: poll reads and writes only the one pollfd it's given.
    unsafe { libc::poll(&mut fds, 1, ms) > 0 }
}

/// A note on stderr, with the date and time first.
pub fn stderr_note(msg: &str) {
    let t = Local::now();
    eprintln!("{:04}/{:02}/{:02} {} {msg}", t.year, t.month, t.day, t.time());
}

#[cfg(test)]
mod tests;
