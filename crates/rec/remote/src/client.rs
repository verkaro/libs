//! A client's side of the socket: the engine as a client sees it, a [`Console`]. It subscribes,
//! so the engine pushes it the state, the log and the take list, and it keeps the latest of
//! each. It redials by itself when the engine restarts, and while the engine is down it answers
//! with the last state it had, marked `engine_down`.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use core_time::Local;
use rec_protocol::{
    Command, Console, Control, Hello, ImportRequest, LogLine, Message, PatchMatrix, PatchOp, ProjectChange,
    ProjectInfo, Refusal, Request, Rig, Role, State, Status, TakeFiles, TakeInfo, TakeOp, TrackEdit,
    TrackList, VERSION, WindSettings,
};
use serde_json::Value;

use crate::stderr_note;

/// A command while the engine can't be reached.
pub const ENGINE_DOWN: &str = "the engine isn't running";

const CALL_TIMEOUT: Duration = Duration::from_secs(2);
const REDIAL_EVERY: Duration = Duration::from_millis(500);
/// With no push for this long, the engine counts as down.
const QUIET: Duration = Duration::from_secs(1);
/// The most log lines kept for a console that isn't reading them.
const LOG_KEPT: usize = 1000;
const SILENCE_DB: f32 = -120.0;

#[derive(Default)]
struct Inner {
    /// The write half of the connection, if there is one.
    link: Option<UnixStream>,
    /// Counts connections, so a reader thread can tell whether its connection is still the one.
    generation: u64,
    hello: Hello,
    /// The latest state pushed.
    last: State,
    /// The peaks since the console's previous state.
    peaks: Vec<f32>,
    last_push: Option<Instant>,
    log: Vec<LogLine>,
    takes: Vec<TakeInfo>,
    /// Requests waiting for their responses, by id.
    waiting: HashMap<u64, SyncSender<Message>>,
    next_id: u64,
}

/// The engine, over its socket.
pub struct Client {
    path: PathBuf,
    role: Role,
    hz: u32,
    inner: Mutex<Inner>,
}

/// Why a connection didn't come about.
enum Dial {
    /// Nothing there yet, or it went away: try again.
    Absent,
    /// The engine answered, and said no (busy, another protocol): tell the user.
    Refused(String),
}

impl Client {
    /// Connects to the engine at path as role, with the state pushed hz times a second, waiting
    /// until the engine is there or stop is set (then None). Afterwards it redials by itself
    /// whenever the connection goes, until stop is set.
    pub fn dial(
        path: &Path,
        role: Role,
        hz: u32,
        stop: Arc<AtomicBool>,
    ) -> Result<Option<Arc<Client>>, String> {
        let c = Arc::new(Client { path: path.to_path_buf(), role, hz, inner: Mutex::default() });
        let mut waiting = false;
        loop {
            match c.connect() {
                Ok(()) => break,
                Err(Dial::Refused(e)) => return Err(e),
                Err(Dial::Absent) => {}
            }
            if !waiting {
                stderr_note(&format!("waiting for the engine at {}", path.display()));
                waiting = true;
            }
            if sleep_unless(&stop, REDIAL_EVERY) {
                return Ok(None);
            }
        }
        // The first push, so there's a state, with the track count, from the start.
        let t = Instant::now();
        while c.lock().last_push.is_none() && t.elapsed() < CALL_TIMEOUT {
            thread::sleep(Duration::from_millis(5));
        }
        let rc = c.clone();
        thread::spawn(move || rc.redial(&stop));
        Ok(Some(c))
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn connect(self: &Arc<Self>) -> Result<(), Dial> {
        let (s, hello) = open(&self.path)?;
        let mut w = s.try_clone().map_err(|_| Dial::Absent)?;
        let intro = [
            Request::Control(Control::Hello { role: self.role }).encode(Some(0)),
            Request::Control(Control::Subscribe { hz: self.hz }).encode(Some(0)),
        ];
        for line in intro {
            w.write_all(format!("{line}\n").as_bytes()).map_err(|_| Dial::Absent)?;
        }
        let generation = {
            let mut st = self.lock();
            st.generation += 1;
            st.link = Some(w);
            st.hello = hello;
            st.last_push = None;
            st.generation
        };
        let c = self.clone();
        thread::spawn(move || c.read(s, generation));
        Ok(())
    }

    /// Reads what the engine sends until the connection ends.
    fn read(&self, s: UnixStream, generation: u64) {
        let _ = s.set_read_timeout(None);
        let mut r = BufReader::new(s);
        let mut line = String::new();
        loop {
            line.clear();
            if !matches!(r.read_line(&mut line), Ok(n) if n > 0) {
                break;
            }
            let Ok(m) = serde_json::from_str::<Message>(&line) else { break };
            let mut st = self.lock();
            if st.generation != generation {
                return;
            }
            if let Some(re) = m.re {
                if let Some(tx) = st.waiting.remove(&re) {
                    let _ = tx.try_send(m);
                }
                continue;
            }
            if let Some(s) = m.state {
                if st.peaks.len() != s.tracks.len() {
                    st.peaks = vec![SILENCE_DB; s.tracks.len()];
                }
                for (p, t) in st.peaks.iter_mut().zip(&s.tracks) {
                    *p = p.max(t.peak_db);
                }
                st.last = s;
                st.last_push = Some(Instant::now());
            }
            if let Some(l) = m.log {
                st.log.push(l);
                if st.log.len() > LOG_KEPT {
                    st.log.remove(0);
                }
            }
            if let Some(t) = m.takes {
                st.takes = t;
            }
        }
        let mut st = self.lock();
        if st.generation == generation {
            if let Some(w) = st.link.take() {
                let _ = w.shutdown(std::net::Shutdown::Both);
            }
            st.waiting.clear(); // their callers hear the engine is down
        }
    }

    /// Reconnects whenever the connection has gone, until stop is set.
    fn redial(self: &Arc<Self>, stop: &AtomicBool) {
        loop {
            while self.lock().link.is_some() {
                if sleep_unless(stop, Duration::from_millis(50)) {
                    self.close();
                    return;
                }
            }
            self.note(&format!("lost the engine; redialling {}", self.path.display()));
            let mut refused = String::new();
            loop {
                match self.connect() {
                    Ok(()) => break,
                    Err(Dial::Refused(e)) if e != refused => {
                        self.note(&e);
                        refused = e;
                    }
                    Err(_) => {}
                }
                if sleep_unless(stop, REDIAL_EVERY) {
                    return;
                }
            }
            self.note("the engine is back");
        }
    }

    /// A line of the client's own among the engine's, for the screens.
    fn note(&self, text: &str) {
        let line = LogLine { time: Local::now().time(), warn: true, text: text.to_string() };
        self.lock().log.push(line);
    }

    /// Sends one request and waits for its response.
    fn call(&self, req: Request) -> Result<Message, Refusal> {
        let down = || Refusal::Other(ENGINE_DOWN.into());
        let (tx, rx) = sync_channel(1);
        {
            let mut st = self.lock();
            st.next_id += 1;
            let id = st.next_id;
            let line = format!("{}\n", req.encode(Some(id)));
            let Some(w) = st.link.as_mut() else { return Err(down()) };
            if w.write_all(line.as_bytes()).is_err() {
                if let Some(w) = st.link.take() {
                    let _ = w.shutdown(std::net::Shutdown::Both);
                }
                return Err(down());
            }
            st.waiting.insert(id, tx);
        }
        rx.recv_timeout(CALL_TIMEOUT).map_err(|_| down())
    }

    /// Drops the connection.
    pub fn close(&self) {
        if let Some(w) = self.lock().link.take() {
            let _ = w.shutdown(std::net::Shutdown::Both);
        }
    }
}

impl Console for Client {
    fn hello(&self) -> Hello {
        self.lock().hello.clone()
    }

    /// While the engine is down, the last state it had, with the meters at rest.
    fn state(&self) -> State {
        let mut st = self.lock();
        let up = st.link.is_some() && st.last_push.is_some_and(|t| t.elapsed() < QUIET);
        let mut s = st.last.clone();
        for (t, p) in s.tracks.iter_mut().zip(&st.peaks) {
            t.peak_db = if up { *p } else { SILENCE_DB };
        }
        st.peaks.fill(SILENCE_DB);
        s.health.engine_down = !up;
        s
    }

    /// The answer takes the peaks since the last push with it, so they're put by for `state`.
    fn state_now(&self) -> Result<State, Refusal> {
        let m = self.call(Request::Control(Control::State))?;
        let s = m.err.map_or(m.state, |_| None).ok_or_else(|| Refusal::Other("no state came".into()))?;
        let mut st = self.lock();
        if st.peaks.len() == s.tracks.len() {
            for (p, t) in st.peaks.iter_mut().zip(&s.tracks) {
                *p = p.max(t.peak_db);
            }
        }
        Ok(s)
    }

    fn log(&self) -> Vec<LogLine> {
        std::mem::take(&mut self.lock().log)
    }

    /// While the engine is down, the last list.
    fn takes(&self) -> Vec<TakeInfo> {
        self.lock().takes.clone()
    }

    fn command(&self, c: Command) -> Result<(), Refusal> {
        match self.call(Request::Command(c))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// The staged edits are the connection's: after a redial they're gone.
    fn patch(&self, op: PatchOp) -> Result<PatchMatrix, Refusal> {
        let m = self.call(Request::Patch(op))?;
        match (m.err, m.patch) {
            (Some(e), _) => Err(e),
            (None, Some(matrix)) => Ok(matrix),
            (None, None) => Err(Refusal::Other("the engine sent no matrix".into())),
        }
    }

    fn take_op(&self, op: TakeOp) -> Result<TakeFiles, Refusal> {
        let m = self.call(Request::Takes(op))?;
        match (m.err, m.take_files) {
            (Some(e), _) => Err(e),
            (None, Some(f)) => Ok(f),
            (None, None) => Err(Refusal::Other("the engine sent no takes".into())),
        }
    }

    fn rig(&self) -> Result<Rig, Refusal> {
        let m = self.call(Request::Control(Control::Rig))?;
        match (m.err, m.rig) {
            (Some(e), _) => Err(e),
            (None, Some(rig)) => Ok(rig),
            (None, None) => Err(Refusal::Other("the engine sent no rig".into())),
        }
    }

    fn export(&self, take: u32) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::Export { take }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn export_stop(&self) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::ExportStop))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn project(&self) -> Result<ProjectInfo, Refusal> {
        let m = self.call(Request::Control(Control::Project))?;
        match (m.err, m.project) {
            (Some(e), _) => Err(e),
            (None, Some(p)) => Ok(p),
            (None, None) => Err(Refusal::Other("the engine sent no settings".into())),
        }
    }

    fn project_set(&self, set: ProjectChange) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::ProjectSet { set }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn set_wind(&self, wind: WindSettings) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::SetWind { wind }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn interface(&self) -> Result<rec_protocol::PanelInfo, Refusal> {
        let m = self.call(Request::Control(Control::Interface))?;
        match (m.err, m.interface) {
            (Some(e), _) => Err(e),
            (None, Some(x)) => Ok(x),
            (None, None) => Err(Refusal::Other("the engine sent no interface".into())),
        }
    }

    fn interface_save(
        &self,
        captures: std::collections::BTreeMap<String, String>,
        clock: Option<String>,
        prints: std::collections::BTreeMap<String, String>,
    ) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::InterfaceSave { captures, clock, prints }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn surface_track(&self, focus: rec_protocol::SurfaceFocus) -> Result<(), Refusal> {
        let rec_protocol::SurfaceFocus { track, mix, input, open } = focus;
        match self.call(Request::Control(Control::SurfaceTrack { track, mix, input, open }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn mixes(&self) -> Result<Vec<rec_protocol::MixInfo>, Refusal> {
        let m = self.call(Request::Control(Control::Mixes))?;
        match (m.err, m.mixes) {
            (Some(e), _) => Err(e),
            (None, Some(x)) => Ok(x),
            (None, None) => Err(Refusal::Other("the engine sent no mixes".into())),
        }
    }

    fn inputs(&self) -> Result<Vec<rec_protocol::TrackInput>, Refusal> {
        let m = self.call(Request::Control(Control::Inputs))?;
        match (m.err, m.inputs) {
            (Some(e), _) => Err(e),
            (None, Some(x)) => Ok(x),
            (None, None) => Err(Refusal::Other("the engine sent no inputs".into())),
        }
    }

    fn tracks(&self) -> Result<TrackList, Refusal> {
        let m = self.call(Request::Control(Control::Tracks))?;
        match (m.err, m.track_list) {
            (Some(e), _) => Err(e),
            (None, Some(t)) => Ok(t),
            (None, None) => Err(Refusal::Other("the engine sent no track list".into())),
        }
    }

    fn tracks_set(&self, tracks: Vec<TrackEdit>) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::TracksSet { tracks }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn import(&self, req: ImportRequest) -> Result<(), Refusal> {
        let ImportRequest { files, names, track, new_take } = req;
        match self.call(Request::Control(Control::Import { files, names, track, new_take }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    fn import_stop(&self) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::ImportStop))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    /// The connection goes with the engine; the client dials the new one by itself.
    fn restart_engine(&self, measure: bool) -> Result<(), Refusal> {
        match self.call(Request::Control(Control::RestartEngine { measure }))?.err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

/// Connects to the engine at path and reads its hello.
fn open(path: &Path) -> Result<(UnixStream, Hello), Dial> {
    let s = UnixStream::connect(path).map_err(|_| Dial::Absent)?;
    let _ = s.set_read_timeout(Some(CALL_TIMEOUT));
    let _ = s.set_write_timeout(Some(CALL_TIMEOUT));
    let mut line = String::new();
    let mut r = BufReader::new(s.try_clone().map_err(|_| Dial::Absent)?);
    if !matches!(r.read_line(&mut line), Ok(n) if n > 0) {
        return Err(Dial::Absent);
    }
    let v: Value = serde_json::from_str(&line).map_err(|_| Dial::Absent)?;
    if let Ok(Message { err: Some(e), .. }) = serde_json::from_value::<Message>(v.clone()) {
        return Err(Dial::Refused(format!("the engine at {}: {e}", path.display())));
    }
    let version = v.get("protocol").or_else(|| v.get("version")).and_then(Value::as_u64).unwrap_or(0);
    if version != VERSION as u64 {
        return Err(Dial::Refused(format!(
            "the engine running speaks protocol {version}, this dexter {VERSION}: stop it with \
             dexter --stop (not while recording), then start again"
        )));
    }
    let hello = serde_json::from_value(v).map_err(|e| Dial::Refused(format!("the engine's hello: {e}")))?;
    Ok((s, hello))
}

/// One request on a connection of its own, which isn't a client the others see.
fn once(path: &Path, req: Request) -> io::Result<Message> {
    let (s, _) = open(path).map_err(|e| match e {
        Dial::Absent => io::Error::new(io::ErrorKind::NotFound, "no engine answered"),
        Dial::Refused(e) => io::Error::other(e),
    })?;
    let mut w = s.try_clone()?;
    w.write_all(format!("{}\n", req.encode(Some(1))).as_bytes())?;
    let mut r = BufReader::new(s);
    let mut line = String::new();
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        let m: Message = serde_json::from_str(&line).map_err(io::Error::other)?;
        if m.re == Some(1) {
            return Ok(m);
        }
    }
}

/// The engine's status, if one answers at path.
pub fn status(path: &Path) -> Option<Status> {
    once(path, Request::Control(Control::Status)).ok()?.status
}

/// Asks the engine to stop: refused while it records ([`Refusal::Recording`]), unless force. It
/// returns the engine's status as it was asked. The engine then ends its take, if any, and exits.
pub fn stop_engine(path: &Path, force: bool) -> Result<Status, Refusal> {
    let m = once(path, Request::Control(Control::StopEngine { force }))
        .map_err(|e| Refusal::Other(e.to_string()))?;
    match (m.err, m.status) {
        (Some(e), _) => Err(e),
        (None, Some(st)) => Ok(st),
        (None, None) => Err(Refusal::Other("the engine didn't say what it is".into())),
    }
}

/// Sleeps for d, or less if stop is set; whether it was.
fn sleep_unless(stop: &AtomicBool, d: Duration) -> bool {
    let step = Duration::from_millis(20);
    let mut left = d;
    while !left.is_zero() {
        if stop.load(Ordering::Relaxed) {
            return true;
        }
        let s = left.min(step);
        thread::sleep(s);
        left -= s;
    }
    stop.load(Ordering::Relaxed)
}
