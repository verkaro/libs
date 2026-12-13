//! The test kit, for a tool's tests of the servers' contract (`RFC-serve-contract.md`; written
//! for the suite, 2026-12-01). With the `kit` feature, in a tool's dev-dependencies.
//!
//! A tool's server on `127.0.0.1:0` in a thread, any number of clients by name, and one
//! transcript of who sent and got what, in order, for a golden file:
//!
//! ```text
//! ada > {"cmd":"who","user":"ada","host":"tablet","speaks":3}
//! ada < {"type":"done","text":"you're ada@tablet"}
//! ```
//!
//! A test reads each message it expects, so the transcript is in the order the test asked for
//! them, whatever order the threads ran in.

use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use web_ws::client::{self, Msg};

use crate::{Clients, Server, Tool};

/// How long a client waits for a message before the test fails.
const WAIT: Duration = Duration::from_secs(5);

/// Who sent and got what, in order. Cheap to clone: clones share it.
#[derive(Clone, Default)]
pub struct Transcript(Arc<Mutex<Vec<String>>>);

impl Transcript {
    /// Adds a line of the test's own: what it did that isn't a message (`-- bo leaves`).
    pub fn say(&self, line: &str) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(line.to_string());
    }

    /// The whole of it, a line each, ending in a newline.
    pub fn text(&self) -> String {
        let lines = self.0.lock().unwrap_or_else(|e| e.into_inner());
        lines.iter().map(|l| format!("{l}\n")).collect()
    }
}

/// Compares `text` with the golden file at `path`, or writes it there with `BLESS=1`.
pub fn golden(path: &Path, text: &str) {
    if std::env::var_os("BLESS").is_some() {
        if let Some(d) = path.parent() {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(path, text).unwrap();
        return;
    }
    let want =
        fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e} (BLESS=1 writes it)", path.display()));
    if want != text {
        let at = want
            .lines()
            .zip(text.lines())
            .position(|(a, b)| a != b)
            .unwrap_or(want.lines().count().min(text.lines().count()));
        panic!(
            "{} differs at line {}:\n  want {:?}\n  got  {:?}\n--- got, whole:\n{text}",
            path.display(),
            at + 1,
            want.lines().nth(at),
            text.lines().nth(at)
        );
    }
}

/// A tool's server, running, and the transcript its clients write to.
pub struct Kit<T: Tool> {
    pub server: Server<T>,
    pub tool: Arc<T>,
    /// `127.0.0.1:port`.
    pub addr: String,
    pub transcript: Transcript,
    thread: Option<thread::JoinHandle<()>>,
}

impl<T: Tool> Kit<T> {
    /// Serves `tool`, which keeps a clone of `clients` to send with, ticking `ticks` a second.
    pub fn start(tool: Arc<T>, clients: Clients, ticks: u32) -> Kit<T> {
        let server = Server::new(tool.clone(), clients);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let s = server.clone();
        let thread = Some(thread::spawn(move || s.serve(l, ticks).unwrap()));
        Kit { server, tool, addr, transcript: Transcript::default(), thread }
    }

    /// A client connected, named for the transcript. Connect them in the order their numbers
    /// are wanted: the server numbers them as they arrive.
    pub fn client(&self, name: &str) -> KitClient {
        let (r, w) = client::connect(&self.addr, "/ws").unwrap();
        r.set_read_timeout(Some(WAIT)).unwrap();
        KitClient { name: name.to_string(), r, w, transcript: self.transcript.clone() }
    }
}

impl<T: Tool> Drop for Kit<T> {
    fn drop(&mut self) {
        self.server.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// One client of a [`Kit`].
pub struct KitClient {
    pub name: String,
    r: client::Reader,
    w: client::Writer,
    transcript: Transcript,
}

impl KitClient {
    /// Sends a message, written down as `name > text`.
    pub fn send(&self, text: &str) {
        self.transcript.say(&format!("{} > {text}", self.name));
        self.w.send_text(text).unwrap();
    }

    /// The next message, written down as `name < text`. Fails the test after 5 s without one.
    pub fn read(&mut self) -> String {
        let text = match self.r.read() {
            Ok(Msg::Text(t)) => t,
            Ok(Msg::Binary(b)) => format!("({} bytes, binary)", b.len()),
            Err(e) => panic!("{} waited for a message: {e}", self.name),
        };
        self.transcript.say(&format!("{} < {text}", self.name));
        text
    }

    /// Reads past the next `n` messages without writing them down: what a test isn't about.
    pub fn skip(&mut self, n: usize) {
        for _ in 0..n {
            if let Err(e) = self.r.read() {
                panic!("{} waited for a message: {e}", self.name);
            }
        }
    }

    /// Whether nothing comes within `ms`: for what a client mustn't be sent. Leaves the reader
    /// waiting 5 s again after.
    pub fn quiet(&mut self, ms: u64) -> bool {
        self.r.set_read_timeout(Some(Duration::from_millis(ms))).unwrap();
        let quiet = self.r.read().is_err();
        self.r.set_read_timeout(Some(WAIT)).unwrap();
        quiet
    }

    /// Closes its connection, written down as `-- name leaves`.
    pub fn leave(self) {
        self.transcript.say(&format!("-- {} leaves", self.name));
        self.w.close();
    }
}
