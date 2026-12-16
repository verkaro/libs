//! A JACK client of MIDI ports, as many in and out as a tool names, with its [`Process`] on
//! JACK's thread: each period it's handed what arrived, at its frames, and says what goes out,
//! at its frames. Written here, 2026-12-14, for midl, after `jack-play` and `jack-record`: the
//! client is opened on the server `JACK_DEFAULT_SERVER` names, never starting jackd; the
//! connections it's told are wanted are made whenever both ports exist and cut only when taken
//! out of the wanted ones, never someone else's, and none unless asked; and when jackd comes
//! back the client is opened again, with a new processor.
//!
//! A processor that wants it is told where JACK's transport is, each period ([`Transport`]):
//! exactly, where `jack-transport` looks every 10 ms. It's never moved from here.
//!
//! What a processor is sent from other threads, and what it sends back, are its own rings.
//! [`Client::ports`] lists the graph's MIDI ports, for a tool to offer.

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use core_midi::Batch;
use jack::{Control, MidiIn, MidiOut, Port, PortFlags, ProcessScope, RawMidi, TransportState};
use jack_client::{JackGraph, Notices, Notify, lock_memory, reconcile};

#[cfg(test)]
mod tests;

/// How many events a period can hold, each way, and their bytes in all. More are dropped and
/// counted in [`Status::lost`].
pub const EVENTS: usize = 1024;
pub const BYTES: usize = 16 * 1024;

/// How often the keeper looks at the graph.
const TICK: Duration = Duration::from_millis(100);
/// How often it tries to open the client while JACK is away.
const RETRY: Duration = Duration::from_secs(1);

/// The period being processed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Period {
    /// Frames from the first period this processor was given to the start of this one, by
    /// JACK's clock: it jumps past any periods lost.
    pub start: u64,
    pub frames: u32,
    pub rate: u32,
}

/// JACK's transport at a period's first frame. Read, never moved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transport {
    pub rolling: bool,
    /// About to roll, held at `frame` until every client is ready: a period at least, at a start
    /// and when it's moved as it rolls. Neither this nor `rolling` is stopped.
    pub starting: bool,
    /// Where it is, in frames: 32 bits, as JACK has it.
    pub frame: u32,
}

/// What runs on JACK's thread.
pub trait Process: Send + 'static {
    /// Where JACK's transport is, said before each period's [`process`](Process::process). It
    /// may allocate, lock and block no more than that may.
    fn transport(&mut self, _: Transport) {}

    /// One period. `input` holds what arrived, in the order of its frames, `port` counting the
    /// inputs as they were named. What's pushed to `output`, in any order, goes out on the
    /// output `port` at that frame (the last frame, if past the period). Nothing here may
    /// allocate, lock, block or make a syscall.
    ///
    /// A processor whose server went away is never called again, nor dropped.
    fn process(&mut self, period: Period, input: &Batch, output: &mut Batch);
}

/// What the client and the rest share.
#[derive(Default)]
pub struct Status {
    pub attached: AtomicBool,
    pub rate: AtomicU32,
    pub period: AtomicU32,
    pub xruns: AtomicU64,
    /// Events dropped for want of room, or sent to a port that isn't there, since the start.
    pub lost: AtomicU64,
    /// One more each time the client is opened.
    pub session: AtomicU64,
}

impl jack_client::Counts for Status {
    fn xrun(&self) {
        self.xruns.fetch_add(1, Ordering::Relaxed);
    }
    fn rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
    }
}

/// The graph's MIDI ports by their full names, this client's own among them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ports {
    /// Ports MIDI comes out of: what an input can be connected from.
    pub sources: Vec<String>,
    /// Ports MIDI goes into: what an output can be connected to.
    pub sinks: Vec<String>,
}

/// JACK's frame time, 32 bits that wrap (in a day, at 48 kHz), counted on in 64.
#[derive(Default)]
struct Clock {
    last: Option<u32>,
    at: u64,
}

impl Clock {
    fn at(&mut self, now: u32) -> u64 {
        if let Some(last) = self.last {
            self.at += u64::from(now.wrapping_sub(last));
        }
        self.last = Some(now);
        self.at
    }
}

struct Handler<P> {
    ins: Vec<Port<MidiIn>>,
    outs: Vec<Port<MidiOut>>,
    process: P,
    input: Batch,
    output: Batch,
    clock: Clock,
    rate: u32,
    status: Arc<Status>,
}

impl<P: Process> jack::ProcessHandler for Handler<P> {
    fn process(&mut self, client: &jack::Client, ps: &ProcessScope) -> Control {
        let frames = ps.n_frames();
        let period = Period { start: self.clock.at(ps.last_frame_time()), frames, rate: self.rate };
        self.input.clear();
        for (i, port) in self.ins.iter().enumerate() {
            for m in port.iter(ps) {
                self.input.push(i, m.time, m.bytes);
            }
        }
        self.input.sort();
        self.output.clear();
        if let Ok(t) = client.transport().query() {
            let (rolling, starting) =
                (t.state == TransportState::Rolling, t.state == TransportState::Starting);
            self.process.transport(Transport { rolling, starting, frame: t.pos.frame() });
        }
        self.process.process(period, &self.input, &mut self.output);
        self.output.sort();
        let mut lost = u64::from(self.input.dropped()) + u64::from(self.output.dropped());
        lost += self.output.iter().filter(|e| e.port >= self.outs.len()).count() as u64;
        for (i, port) in self.outs.iter_mut().enumerate() {
            // A writer clears the port's buffer, so every port has one every period.
            let mut w = port.writer(ps);
            for e in self.output.iter().filter(|e| e.port == i) {
                let time = e.frame.min(frames.saturating_sub(1));
                if w.write(&RawMidi { time, bytes: e.bytes }).is_err() {
                    lost += 1;
                }
            }
        }
        if lost > 0 {
            self.status.lost.fetch_add(lost, Ordering::Relaxed);
        }
        Control::Continue
    }
}

enum Msg {
    Links(BTreeSet<(String, String)>),
}

/// The client, running.
pub struct Client {
    status: Arc<Status>,
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    ports: Arc<Mutex<Ports>>,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    /// The client `name`, with these ports, opened now if JACK is there, else as soon as it is;
    /// its ports kept connected as `links` says (source, destination, both full names; empty to
    /// connect nothing). `make` is asked for a processor, at JACK's rate, each time it's opened.
    pub fn jack<P: Process>(
        name: &str,
        inputs: &[&str],
        outputs: &[&str],
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Client {
        let status = Arc::new(Status::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let ports = Arc::new(Mutex::new(Ports::default()));
        let owned = |p: &[&str]| p.iter().map(|s| s.to_string()).collect();
        let k = Keeper {
            name: name.to_string(),
            inputs: owned(inputs),
            outputs: owned(outputs),
            status: status.clone(),
            stop: stop.clone(),
            ports: ports.clone(),
            rx,
            links,
            make,
        };
        let thread = thread::Builder::new().name("midi".into()).spawn(move || keep(k)).expect("a thread");
        Client { status, tx, stop, ports, thread: Some(thread) }
    }

    /// From now on, these connections.
    pub fn want(&self, links: BTreeSet<(String, String)>) {
        let _ = self.tx.send(Msg::Links(links));
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// The graph's MIDI ports, as last seen; none while JACK is away. Looked at again within a
    /// tenth of a second of the graph changing.
    pub fn ports(&self) -> Ports {
        self.ports.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Closes the client. What a processor has sounding is its tool's to end first.
    pub fn stop(mut self) {
        self.halt();
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.halt();
    }
}

/// The keeper's side.
struct Keeper<F> {
    name: String,
    inputs: Vec<String>,
    outputs: Vec<String>,
    status: Arc<Status>,
    stop: Arc<AtomicBool>,
    ports: Arc<Mutex<Ports>>,
    rx: Receiver<Msg>,
    links: BTreeSet<(String, String)>,
    make: F,
}

impl<F> Keeper<F> {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Waits up to `d` for messages, taking all there are. Returns the connections that were
    /// wanted and no longer are, if the wanted ones changed.
    fn wait(&mut self, d: Duration) -> Option<Vec<(String, String)>> {
        let first = match self.rx.recv_timeout(d) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        };
        let mut cuts = Vec::new();
        for Msg::Links(new) in std::iter::once(first).chain(self.rx.try_iter()) {
            cuts.extend(self.links.difference(&new).cloned());
            self.links = new;
        }
        // Cut and wanted again before we got to it: not a cut.
        cuts.retain(|c| !self.links.contains(c));
        Some(cuts)
    }

    fn found(&self, ports: Ports) {
        *self.ports.lock().unwrap_or_else(PoisonError::into_inner) = ports;
    }

    fn note(&self, msg: &str) {
        eprintln!("{}: {msg}", self.name);
    }
}

/// The keeper: opens the client and keeps it, until stopped.
fn keep<P: Process, F: FnMut(u32) -> P>(mut k: Keeper<F>) {
    let mut away_said = false;
    while !k.stopping() {
        match open(&mut k) {
            Ok((active, notices)) => {
                away_said = false;
                run(&mut k, active, &notices);
            }
            Err(e) => {
                k.status.attached.store(false, Ordering::Release);
                if !away_said {
                    k.note(&format!("waiting for JACK: {e}"));
                    away_said = true;
                }
                // Sleep a tick at a time, taking messages, so a stop isn't kept waiting.
                let mut left = RETRY;
                while !k.stopping() && !left.is_zero() {
                    let t = left.min(TICK);
                    k.wait(t);
                    left = left.saturating_sub(t);
                }
            }
        }
    }
}

type Active<P> = jack::AsyncClient<Notify<Status>, Handler<P>>;

fn open<P: Process, F: FnMut(u32) -> P>(k: &mut Keeper<F>) -> io::Result<(Active<P>, Arc<Notices<Status>>)> {
    let client = jack_client::open(&k.name)?;
    let failed = |name: &str, e: jack::Error| io::Error::other(format!("{name}: {e}"));
    let ins = k
        .inputs
        .iter()
        .map(|n| client.register_port(n, MidiIn::default()).map_err(|e| failed(n, e)))
        .collect::<io::Result<Vec<_>>>()?;
    let outs = k
        .outputs
        .iter()
        .map(|n| client.register_port(n, MidiOut::default()).map_err(|e| failed(n, e)))
        .collect::<io::Result<Vec<_>>>()?;
    let (rate, period) = (client.sample_rate(), client.buffer_size());
    let handler = Handler {
        ins,
        outs,
        process: (k.make)(rate),
        input: Batch::with_capacity(EVENTS, BYTES),
        output: Batch::with_capacity(EVENTS, BYTES),
        clock: Clock::default(),
        rate,
        status: k.status.clone(),
    };
    lock_memory(|m| k.note(m));
    let notices = Notices::new(k.status.clone());
    let active = client
        .activate_async(Notify(notices.clone()), handler)
        .map_err(|e| io::Error::other(format!("can't activate the client: {e}")))?;
    k.status.rate.store(rate, Ordering::Relaxed);
    k.status.period.store(period, Ordering::Relaxed);
    k.status.session.fetch_add(1, Ordering::Release);
    k.status.attached.store(true, Ordering::Release);
    k.note(&format!("attached to JACK: {rate} Hz, {period} frames"));
    Ok((active, notices))
}

/// Keeps the client until it's stopped or JACK goes away.
fn run<P: Process, F>(k: &mut Keeper<F>, active: Active<P>, notices: &Notices<Status>) {
    let mut seen = u64::MAX;
    let mut cuts: Vec<(String, String)> = Vec::new();
    let mut dirty = true;
    loop {
        if k.stopping() {
            k.status.attached.store(false, Ordering::Release);
            if let Ok((c, _, _)) = active.deactivate() {
                drop(c);
            }
            return;
        }
        if notices.shut.load(Ordering::Acquire) {
            k.status.attached.store(false, Ordering::Release);
            k.found(Ports::default());
            k.note("JACK went away; waiting for it to come back");
            // The server is gone: closing would wait on it.
            std::mem::forget(active);
            return;
        }
        let g = notices.graph.load(Ordering::Acquire);
        if g != seen || dirty {
            seen = g;
            dirty = false;
            let mut graph = JackGraph(active.as_client());
            for line in reconcile(&mut graph, &k.links, &cuts) {
                k.note(&line);
            }
            cuts.clear();
            let midi = |flags| active.as_client().ports(None, Some("8 bit raw midi"), flags);
            k.found(Ports { sources: midi(PortFlags::IS_OUTPUT), sinks: midi(PortFlags::IS_INPUT) });
        }
        if let Some(c) = k.wait(TICK) {
            cuts.extend(c);
            dirty = true;
        }
    }
}
