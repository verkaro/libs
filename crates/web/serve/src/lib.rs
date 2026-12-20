//! A tool's server, the part every tool has (written for the suite, 2026-11-09, for
//! dexter-irma; BRR, Tape and ducky each hold their own of it, alike, until they move).
//!
//! Over [`web_http`] and [`web_ws`]: the listener, the checks on every connection (the site it
//! came from, `GET` and `HEAD` only), the WebSocket at `/ws`, the clients and what's sent to
//! them, and a tick. A tool brings what's its own through [`Tool`]: what a client is told on
//! connecting, what a command does, the words of a refusal, and any other path it serves.
//!
//! The order of two locks is fixed, so a tool can't deadlock on it: **the tool's own state
//! first, then the clients.** [`Tool::hello`] is handed a way to admit the client, to call
//! while it still holds its state: nothing sent to everyone can then fall between what the
//! client was told on connecting and its place among the clients. [`Clients::send`] is safe to
//! call with the state held, and the crate never calls into the tool with the clients held.
//! [`Tool::left`] says an admitted client has gone, once, after its last command: so a tool
//! that keeps something for each client can let it go.
//!
//! A client that doesn't take what it's sent is closed, never left with part of the state: its
//! queue holds [`QUEUE`] messages, and one more ends it. It connects again and is told
//! everything afresh.
//!
//! The servers' contract (`RFC-serve-contract.md`, 2026-12-01) is held here in its common parts,
//! for a tool to keep in its own state: [`Who`] and [`May`], who a client is and whether it may
//! change things ([`Who::here`] and [`hostname`] for a client's and a server's own); [`Versions`], the versions served fully; [`People`], each client's bookkeeping
//! and presence; [`stale`], a stale refusal's words; [`Watch`], files changed under the server;
//! and, with the `kit` feature, [`kit`], two clients and a transcript for a tool's tests.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

pub use web_http::Request;
use web_ws::OP_TEXT;

#[cfg(test)]
mod contract;
#[cfg(any(test, feature = "kit"))]
pub mod kit;
mod people;
#[cfg(test)]
mod tests;
mod watch;
mod who;

pub use people::{People, Present};
pub use watch::Watch;
pub use who::{By, May, Versions, Who, hostname, stale, when};

/// How many messages can wait for one client.
pub const QUEUE: usize = 256;
/// How long a connection can say nothing before it's closed. Under test, less.
const SILENT: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 5 });
/// How long the listener sleeps when nobody is connecting.
const IDLE: Duration = Duration::from_millis(50);

/// One client's number, from 1, never given twice.
pub type Id = u64;

struct Client {
    tx: SyncSender<Arc<[u8]>>,
    writer: web_ws::Writer,
}

/// The clients connected, and the way to send to them. Cheap to clone: clones share it.
#[derive(Clone, Default)]
pub struct Clients(Arc<Mutex<HashMap<Id, Client>>>);

impl Clients {
    pub fn new() -> Clients {
        Clients::default()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Id, Client>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// How many are connected.
    pub fn count(&self) -> usize {
        self.lock().len()
    }

    /// Sends `text` to every client. One that can't take it is closed.
    pub fn send(&self, text: &str) {
        let data: Arc<[u8]> = text.as_bytes().into();
        let mut clients = self.lock();
        clients.retain(|_, c| Self::queue(c, data.clone()));
    }

    /// Sends `text` to one client, if it's still there.
    pub fn send_to(&self, id: Id, text: &str) {
        let mut clients = self.lock();
        if let Some(c) = clients.get(&id)
            && !Self::queue(c, text.as_bytes().into())
        {
            clients.remove(&id);
        }
    }

    /// Queues a message. False if the client is to be forgotten: it was closed here because
    /// its queue is full, or it has gone already.
    fn queue(c: &Client, data: Arc<[u8]>) -> bool {
        match c.tx.try_send(data) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => {
                c.writer.close();
                false
            }
            Err(TrySendError::Disconnected(_)) => false,
        }
    }

    /// Closes every client, for a server that's ending.
    pub fn close(&self) {
        for (_, c) in self.lock().drain() {
            c.writer.close();
        }
    }
}

/// A client being admitted: handed to [`Tool::hello`], which calls [`Joining::admit`] once.
pub struct Joining<'a> {
    clients: &'a Clients,
    id: Id,
    from: &'a str,
    client: Option<Client>,
    admitted: bool,
}

impl Joining<'_> {
    /// Its number.
    pub fn id(&self) -> Id {
        self.id
    }

    /// The address it connected from (`127.0.0.1`, `192.168.1.20`), or `somewhere` when that
    /// couldn't be had: for a tool that lets only some addresses change things.
    pub fn from(&self) -> &str {
        self.from
    }

    /// Sends the client `hello`, in order, and puts it among the clients. Call it holding the
    /// tool's state, so what the client is told is the state as everyone else next hears it
    /// change.
    pub fn admit(&mut self, hello: Vec<String>) {
        let Some(c) = self.client.take() else { return };
        // Counted before the hello is queued: the tool may already have made something for it.
        self.admitted = true;
        for m in hello {
            if !Clients::queue(&c, m.into_bytes().into()) {
                return;
            }
        }
        self.clients.lock().insert(self.id, c);
    }
}

/// What a tool brings to its server.
pub trait Tool: Send + Sync + 'static {
    /// A client has connected: admit it with everything it's to be told, by calling
    /// [`Joining::admit`] while holding whatever that's read from.
    fn hello(&self, joining: &mut Joining);

    /// A message from a client. An error is the reason it's refused, in words.
    fn command(&self, from: Id, data: &[u8]) -> Result<(), String>;

    /// The message that tells a client its command was refused, and why. Each tool's protocol
    /// has its own.
    fn refusal(&self, why: &str) -> String;

    /// Whether to serve a request at all, asked once it has passed [`web_http::same_site`]; a no
    /// is answered with 403. For a tool stricter than that, as one that listens on loopback
    /// alone and has no page: it can refuse every name but loopback's, and every `Origin`. All
    /// pass unless it says otherwise.
    fn allows(&self, _req: &Request) -> bool {
        true
    }

    /// A client that was admitted has gone: it left, it was closed for falling behind, or the
    /// server is ending. Called once for each client [`Joining::admit`] was called for, after its
    /// last [`Tool::command`], with the client already out of the clients and nothing of this
    /// crate's locked: so it may take the tool's state and send to the rest. Never called for a
    /// client `hello` turned away. Not promised when the process itself ends.
    fn left(&self, _id: Id) {}

    /// Called [`Server::serve`]'s `ticks` a second, on a thread of its own.
    fn tick(&self) {}

    /// Any path but `/ws`, already checked for its site and its method (`GET` or `HEAD`): answer
    /// it on `w` and say true, or say false for a 404.
    fn get(&self, _req: &Request, _w: &mut TcpStream) -> bool {
        false
    }

    /// Something worth a line on stderr: a client come or gone, a listener's error.
    fn note(&self, _msg: &str) {}
}

/// A tool's server. Cheap to clone.
pub struct Server<T: Tool> {
    tool: Arc<T>,
    clients: Clients,
    stop: Arc<AtomicBool>,
    next: Arc<AtomicU64>,
}

impl<T: Tool> Clone for Server<T> {
    fn clone(&self) -> Server<T> {
        Server {
            tool: self.tool.clone(),
            clients: self.clients.clone(),
            stop: self.stop.clone(),
            next: self.next.clone(),
        }
    }
}

impl<T: Tool> Server<T> {
    /// A server for `tool`, sending to `clients`: the tool keeps a clone of them to send with.
    pub fn new(tool: Arc<T>, clients: Clients) -> Server<T> {
        Server { tool, clients, stop: Arc::new(AtomicBool::new(false)), next: Arc::new(AtomicU64::new(1)) }
    }

    /// Serves on `l` until [`Server::stop`]: a thread for each connection, and one that calls
    /// [`Tool::tick`] `ticks` times a second (none, for 0).
    pub fn serve(&self, l: TcpListener, ticks: u32) -> io::Result<()> {
        l.set_nonblocking(true)?;
        if ticks > 0 {
            let (tool, stop) = (self.tool.clone(), self.stop.clone());
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    tool.tick();
                    thread::sleep(Duration::from_millis(1000 / ticks as u64));
                }
            });
        }
        while !self.stop.load(Ordering::Relaxed) {
            match l.accept() {
                Ok((s, _)) => {
                    s.set_nonblocking(false)?;
                    let srv = self.clone();
                    thread::spawn(move || srv.connection(s));
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock) => thread::sleep(IDLE),
                Err(e) if matches!(e.kind(), io::ErrorKind::Interrupted) => {}
                Err(e) => self.tool.note(&format!("accept: {e}")),
            }
        }
        self.clients.close();
        Ok(())
    }

    /// Ends [`Server::serve`], within a moment, and closes every client.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn connection(&self, s: TcpStream) {
        let Ok(mut w) = s.try_clone() else { return };
        let from = s.peer_addr().map_or("somewhere".to_string(), |a| a.ip().to_canonical().to_string());
        let mut r = BufReader::new(s);
        // A browser opens connections before it has anything to ask. One that says nothing is
        // closed with nothing said: an answer would be taken for the answer to its next request.
        let _ = r.get_ref().set_read_timeout(Some(SILENT));
        if !r.fill_buf().is_ok_and(|b| !b.is_empty()) {
            return;
        }
        let Ok(req) = web_http::read_head(&mut r) else {
            return web_http::error(&mut w, 400, "400 Bad Request", &[]);
        };
        if !web_http::same_site(&req) || !self.tool.allows(&req) {
            return web_http::error(&mut w, 403, "requests from another site are refused", &[]);
        }
        if req.method != "GET" && req.method != "HEAD" {
            return web_http::error(&mut w, 405, "Method Not Allowed", &[("Allow", "GET, HEAD")]);
        }
        if req.path == "/ws" {
            return match web_ws::handshake_key(&req.method, &req.headers).map(str::to_string) {
                Some(key) => self.client(&key, r, &from),
                None => web_http::error(&mut w, 400, "websocket upgrade required", &[]),
            };
        }
        if !self.tool.get(&req, &mut w) {
            web_http::error(&mut w, 404, "404 page not found", &[]);
        }
    }

    /// One client, from its upgrade until it goes: this thread reads, another writes.
    fn client(&self, key: &str, r: BufReader<TcpStream>, from: &str) {
        let Ok((mut reader, writer)) = web_ws::upgrade(key, r) else { return };
        let (tx, rx) = sync_channel::<Arc<[u8]>>(QUEUE);
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut joining = Joining {
            clients: &self.clients,
            id,
            from,
            client: Some(Client { tx, writer: writer.clone() }),
            admitted: false,
        };
        self.tool.hello(&mut joining);
        let admitted = joining.admitted;
        // A tool that didn't admit it has turned it away: with nothing holding the queue's
        // sending end, the writer below ends at once.
        drop(joining);
        self.tool.note(&format!("a client connected from {from} ({} now)", self.clients.count()));
        let w = writer.clone();
        let writing = thread::spawn(move || {
            for data in rx {
                if w.write(OP_TEXT, &data).is_err() {
                    break;
                }
            }
            w.close();
        });
        while let Ok((op, data)) = reader.read() {
            if op != OP_TEXT {
                continue;
            }
            if let Err(why) = self.tool.command(id, &data) {
                self.clients.send_to(id, &self.tool.refusal(&why));
            }
        }
        // Forgetting it drops the queue's sending end, which ends the writer once it has sent
        // what was waiting.
        self.clients.lock().remove(&id);
        writer.close();
        let _ = writing.join();
        if admitted {
            self.tool.left(id);
        }
        self.tool.note(&format!("the client from {from} left ({} now)", self.clients.count()));
    }
}
