//! The socket's two ends on a stand-in engine: one switch, SAFE, and a log. What a deck does over
//! the socket (takes, peaks, pushes in REC) is tested in Dexter, on its simulation.

use super::*;
use core_scratch::Scratch;
use rec_protocol::{Console, State};
use serde_json::{Value, json};

/// An engine of one switch. It refuses everything but SAFE, as an engine recording would.
#[derive(Default)]
struct Switch {
    safe: AtomicBool,
    recording: AtomicBool,
    log: Mutex<Vec<LogLine>>,
}

impl Engine for Switch {
    fn connect(&self, _: Role) -> Result<ClientId, Refusal> {
        Ok(1)
    }
    fn set_role(&self, _: ClientId, _: Role) {}
    fn disconnect(&self, _: ClientId) {}
    fn state(&self, _: ClientId) -> State {
        let mode = if self.recording.load(Ordering::Relaxed) { Mode::Rec } else { Mode::Stop };
        State { mode, safe: self.safe.load(Ordering::Relaxed), ..State::default() }
    }
    fn takes(&self) -> Vec<TakeInfo> {
        Vec::new()
    }
    fn command(&self, c: Command) -> Result<(), Refusal> {
        match c {
            Command::Safe { on } => self.safe.store(on, Ordering::Relaxed),
            _ => return Err(Refusal::Recording),
        }
        Ok(())
    }
    fn log_since(&self, after: u64) -> (Vec<LogLine>, u64) {
        let l = self.log.lock().unwrap();
        (l.iter().skip(after.min(l.len() as u64) as usize).cloned().collect(), l.len() as u64)
    }
    fn note(&self, text: &str) {
        self.log.lock().unwrap().push(LogLine { text: text.into(), ..LogLine::default() });
    }
    /// Two of its own: `lamp`, which asks, and `dim`, which is refused.
    fn extra(&self, _: ClientId, request: &serde_json::Value) -> Option<Result<Option<Value>, Refusal>> {
        match request["op"].as_str()? {
            "lamp" if request["of"].is_u64() => Some(Ok(Some(json!({"lit": request["of"]})))),
            "touch" => Some(Ok(None)),
            "dim" => Some(Err(Refusal::Rolling)),
            _ => None,
        }
    }
}

/// The engine served on a socket, until it's dropped.
struct Served {
    engine: Arc<Switch>,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<io::Result<()>>>,
}

impl Served {
    fn start(path: &Path) -> Served {
        let (engine, stop) = (Arc::new(Switch::default()), Arc::new(AtomicBool::new(false)));
        let l = listen(path).unwrap();
        let (served, until) = (engine.clone(), stop.clone());
        let thread = thread::spawn(move || {
            let of = l.listener.try_clone()?;
            serve(of, served, Hello::default(), Status { pid: 7, ..Status::default() }, until, Arc::default())
        });
        Served { engine, stop, thread: Some(thread) }
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap().unwrap();
    }
}

#[test]
fn a_client_and_its_engine() {
    let dir = Scratch::new("rec-remote-client");
    let sock = dir.join("e.sock");
    let served = Served::start(&sock);
    let stop = Arc::new(AtomicBool::new(false));
    let c = Client::dial(&sock, Role::Deck, 50, stop.clone()).unwrap().unwrap();
    assert_eq!(c.hello().protocol, VERSION, "the socket's, whatever the engine's hello said");
    c.command(Command::Safe { on: true }).unwrap();
    assert!(served.engine.safe.load(Ordering::Relaxed));
    assert!(c.state_now().unwrap().safe);
    assert_eq!(c.command(Command::Rtz), Err(Refusal::Recording), "a refusal, as the engine gave it");
    assert_eq!(served.engine.log.lock().unwrap()[0].text, "deck server connected");
    stop.store(true, Ordering::Relaxed);
    c.close();
}

#[test]
fn stopped_by_a_client_but_not_in_rec_unforced() {
    let dir = Scratch::new("rec-remote-stop");
    let sock = dir.join("e.sock");
    let served = Served::start(&sock);
    assert_eq!(status(&sock).unwrap().pid, 7);
    served.engine.recording.store(true, Ordering::Relaxed);
    assert_eq!(stop_engine(&sock, false), Err(Refusal::Recording));
    assert!(!served.stop.load(Ordering::Relaxed));
    assert_eq!(stop_engine(&sock, true).unwrap().mode, Mode::Rec);
    assert!(served.stop.load(Ordering::Relaxed));
}

#[test]
fn one_engine_on_a_socket() {
    let dir = Scratch::new("rec-remote-listen");
    let sock = dir.join("e.sock");
    let first = listen(&sock).unwrap();
    assert!(engine_listening(&sock));
    assert_eq!(listen(&sock).unwrap_err().kind(), io::ErrorKind::AddrInUse);
    drop(first);
    assert!(!engine_listening(&sock));
    listen(&sock).expect("the socket left behind is replaced");
}

#[test]
fn a_request_of_the_engines_own() {
    let dir = Scratch::new("rec-remote-extra");
    let sock = dir.join("e.sock");
    let _served = Served::start(&sock);
    let mut s = BufReader::new(UnixStream::connect(&sock).unwrap());
    let mut line = String::new();
    s.read_line(&mut line).unwrap();
    let mut ask = |what: &str| {
        s.get_mut().write_all(format!("{what}\n").as_bytes()).unwrap();
        line.clear();
        s.read_line(&mut line).unwrap();
        serde_json::from_str::<Value>(&line).unwrap()
    };
    assert_eq!(ask(r#"{"op":"lamp","of":3,"id":7}"#), json!({"re": 7, "extra": {"lit": 3}}));
    assert_eq!(ask(r#"{"op":"touch"}"#), json!({"ok": true}));
    assert_eq!(ask(r#"{"op":"dim"}"#)["err"]["code"], "rolling");
    // What the engine doesn't know, or can't read, is refused as it always was.
    for bad in [r#"{"op":"lamps","id":8}"#, r#"{"op":"lamp"}"#, r#"{"op":"safe"}"#, r#"{"op":5}"#, "[]", "x"]
    {
        assert_eq!(ask(bad)["err"]["code"], "bad_request", "{bad}");
    }
}
