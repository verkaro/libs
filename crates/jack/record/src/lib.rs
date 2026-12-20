//! A JACK client of two inputs, `in_L` and `in_R`, whose audio is read off JACK's thread
//! through a ring. Written for dexter-like110, 2026-11-04, after `jack-play` (which has
//! outputs and a player): the client is opened on the server `JACK_DEFAULT_SERVER` names, never
//! starting jackd and never opening a sound card; the connections it's told are wanted are made
//! whenever both ports exist and cut only when taken out of the wanted ones, never someone
//! else's; and when jackd goes away and comes back the client is opened again, with a new ring.
//! Dexter could record through it.
//!
//! Any number of named inputs since 2026-12-20, for moldymike's eight mics ([`Capture::inputs`],
//! [`Capture::read_into`], [`links_for`]). The two-input calls, [`Capture::jack`],
//! [`Capture::read`] and [`links`], are as they were.
//!
//! The callback pushes a whole period of every input into the ring, or none of it, counting the
//! frames it had no room for. [`Capture::read`] says [`Chunk::Gap`] whenever what's read next
//! doesn't follow what was read before (frames lost, or a new ring after JACK came back).

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use jack::{AudioIn, ClientOptions, Control, Port, ProcessScope};
use jack_client::{JackGraph, Notices, Notify, lock_memory, reconcile};

#[cfg(test)]
mod tests;

/// The inputs of [`Capture::jack`].
pub const IN: [&str; 2] = ["in_L", "in_R"];
const AUDIO_TYPE: &str = "32 bit float mono audio";
/// How often the keeper looks at the graph.
const TICK: Duration = Duration::from_millis(100);
/// How often it tries to open the client while JACK is away.
const RETRY: Duration = Duration::from_secs(1);

/// What the capture and the rest share.
#[derive(Default)]
pub struct Status {
    pub attached: AtomicBool,
    pub rate: AtomicU32,
    pub period: AtomicU32,
    pub xruns: AtomicU64,
    /// Frames the ring had no room for, since the start.
    pub dropped: AtomicU64,
    /// One more each time the client is opened.
    pub session: AtomicU64,
}

/// What [`Capture::read`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chunk {
    /// This many frames appended to each input's samples (possibly none).
    Frames(usize),
    /// Frames were lost (the ring was full, or JACK went away and came back): what's read next
    /// doesn't follow what was read before. Returned once, before any frames after the loss.
    Gap,
    /// Nothing to read: JACK is away.
    Away,
}

/// The connections for these sources: `left[i]` to `name:in_L`, `right[i]` to `name:in_R`.
pub fn links(name: &str, left: &[String], right: &[String]) -> BTreeSet<(String, String)> {
    links_for(name, &IN, &[left, right])
}

/// The connections for these sources: each of `from[c]` to `name:inputs[c]`.
///
/// # Panics
///
/// If `inputs` and `from` aren't the same length.
pub fn links_for<I: AsRef<str>, S: AsRef<str>>(
    name: &str,
    inputs: &[I],
    from: &[&[S]],
) -> BTreeSet<(String, String)> {
    assert_eq!(inputs.len(), from.len(), "a list of sources for each input");
    let mut out = BTreeSet::new();
    for (input, from) in inputs.iter().zip(from) {
        for f in *from {
            out.insert((f.as_ref().to_string(), format!("{name}:{}", input.as_ref())));
        }
    }
    out
}

/// What's wrong with these input names, if anything: there's at least one, none is empty or
/// has a `:`, and no two are the same.
pub fn check_inputs<I: AsRef<str>>(inputs: &[I]) -> Result<(), String> {
    if inputs.is_empty() {
        return Err("no inputs: a capture needs at least one".into());
    }
    let mut seen = BTreeSet::new();
    for i in inputs {
        let i = i.as_ref();
        if i.is_empty() {
            return Err("an input has no name".into());
        }
        if i.contains(':') {
            return Err(format!("input {i:?}: a name can't hold a ':'"));
        }
        if !seen.insert(i) {
            return Err(format!("input {i:?} is named twice"));
        }
    }
    Ok(())
}

/// The audio ports of the JACK server that give audio out, which the inputs can be connected
/// to, in the server's order (the sound card's first). A client is opened to look and closed at
/// once; `Err` says why if JACK isn't there.
pub fn sources() -> io::Result<Vec<String>> {
    let opts = ClientOptions::NO_START_SERVER;
    let (c, _) = jack::Client::new("as-jack-capture-ports", opts)
        .map_err(|_| io::Error::other("JACK isn't running"))?;
    let all = c.ports(None, Some(AUDIO_TYPE), jack::PortFlags::IS_OUTPUT);
    let physical = c.ports(None, Some(AUDIO_TYPE), jack::PortFlags::IS_OUTPUT | jack::PortFlags::IS_PHYSICAL);
    let mut out = physical.clone();
    out.extend(all.into_iter().filter(|p| !physical.contains(p)));
    Ok(out)
}

enum Msg {
    Links(BTreeSet<(String, String)>),
}

/// The capture, running.
pub struct Capture {
    inputs: Vec<String>,
    status: Arc<Status>,
    tx: Sender<Msg>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    rings: Receiver<rtrb::Consumer<f32>>,
    ring: Option<rtrb::Consumer<f32>>,
    gap: bool,
    seen_dropped: u64,
}

impl Capture {
    /// The client `name` with the two inputs [`IN`], opened now if JACK is there, else as soon
    /// as it is; its inputs kept connected from the `links` (source port, `name:in_L` or
    /// `name:in_R`); a ring of `seconds` at JACK's rate made each time it's opened.
    pub fn jack(name: &str, links: BTreeSet<(String, String)>, seconds: f64) -> Capture {
        Capture::inputs(name, &IN, links, seconds).expect("IN is two good names")
    }

    /// As [`Capture::jack`], with these inputs, in this order: the client's ports, and the
    /// order [`Capture::read_into`] fills. `Err` says what's wrong with the names
    /// ([`check_inputs`]).
    pub fn inputs<I: AsRef<str>>(
        name: &str,
        inputs: &[I],
        links: BTreeSet<(String, String)>,
        seconds: f64,
    ) -> Result<Capture, String> {
        check_inputs(inputs)?;
        let inputs: Vec<String> = inputs.iter().map(|i| i.as_ref().to_string()).collect();
        let status = Arc::new(Status::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (ring_tx, rings) = channel();
        let k = Keeper {
            name: name.to_string(),
            inputs: inputs.clone(),
            status: status.clone(),
            stop: stop.clone(),
            rx,
            links,
            seconds,
            rings: ring_tx,
        };
        let thread = thread::Builder::new().name("capture".into()).spawn(move || keep(k)).expect("a thread");
        Ok(Capture {
            inputs,
            status,
            tx,
            stop,
            thread: Some(thread),
            rings,
            ring: None,
            gap: false,
            seen_dropped: 0,
        })
    }

    /// The inputs' names, in order.
    pub fn input_names(&self) -> &[String] {
        &self.inputs
    }

    /// From now on, these connections.
    pub fn want(&self, links: BTreeSet<(String, String)>) {
        let _ = self.tx.send(Msg::Links(links));
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    /// Appends what's waiting (up to `max` frames) to `l` and `r`; never blocks.
    ///
    /// # Panics
    ///
    /// If the capture hasn't two inputs: [`Capture::read_into`] is for any number.
    pub fn read(&mut self, l: &mut Vec<f32>, r: &mut Vec<f32>, max: usize) -> Chunk {
        assert_eq!(self.inputs.len(), 2, "read is for two inputs; read_into for any number");
        let mut two = [std::mem::take(l), std::mem::take(r)];
        let out = self.read_into(&mut two, max);
        [*l, *r] = two;
        out
    }

    /// Appends what's waiting (up to `max` frames) to each input's samples, `chans[c]` for the
    /// input `c`, all by the same number of frames; never blocks.
    ///
    /// # Panics
    ///
    /// If `chans` isn't one for each input.
    pub fn read_into(&mut self, chans: &mut [Vec<f32>], max: usize) -> Chunk {
        let ch = self.inputs.len();
        assert_eq!(chans.len(), ch, "one list of samples for each input");
        // A new ring after JACK came back: what it holds doesn't follow the old.
        while let Ok(c) = self.rings.try_recv() {
            self.ring = Some(c);
            self.gap = true;
        }
        let dropped = self.status.dropped.load(Ordering::Acquire);
        let lost = dropped != self.seen_dropped;
        if self.gap || lost {
            self.gap = false;
            // What's in the ring is on either side of the loss and can't be told apart: it's
            // dropped, so what's read next follows the loss.
            if let Some(c) = self.ring.as_mut() {
                let n = c.slots();
                if let Ok(chunk) = c.read_chunk(n) {
                    chunk.commit_all();
                }
            }
            // Counted again once the ring is empty: a period dropped while it was still full is
            // part of this loss, not another one.
            self.seen_dropped = self.status.dropped.load(Ordering::Acquire);
            return Chunk::Gap;
        }
        let Some(c) = self.ring.as_mut() else { return Chunk::Away };
        let n = (c.slots() / ch).min(max);
        if n == 0 {
            return if self.status.attached.load(Ordering::Acquire) { Chunk::Frames(0) } else { Chunk::Away };
        }
        let chunk = c.read_chunk(ch * n).expect("slots were counted");
        let (a, b) = chunk.as_slices();
        for v in chans.iter_mut() {
            v.reserve(n);
        }
        // The ring's capacity and every read and write are a whole number of frames, so a frame
        // never straddles the two slices.
        for frame in a.chunks_exact(ch).chain(b.chunks_exact(ch)) {
            for (v, s) in chans.iter_mut().zip(frame) {
                v.push(*s);
            }
        }
        chunk.commit_all();
        Chunk::Frames(n)
    }

    /// Closes the client.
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

impl Drop for Capture {
    fn drop(&mut self) {
        self.halt();
    }
}

/// The keeper's side.
struct Keeper {
    name: String,
    inputs: Vec<String>,
    status: Arc<Status>,
    stop: Arc<AtomicBool>,
    rx: Receiver<Msg>,
    links: BTreeSet<(String, String)>,
    seconds: f64,
    rings: Sender<rtrb::Consumer<f32>>,
}

impl jack_client::Counts for Status {
    fn xrun(&self) {
        self.xruns.fetch_add(1, Ordering::Relaxed);
    }
    fn rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
    }
}

impl Keeper {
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
        let mut take = |k: &mut Keeper, m: Msg| match m {
            Msg::Links(new) => {
                cuts.extend(k.links.difference(&new).cloned());
                k.links = new;
            }
        };
        take(self, first);
        while let Ok(m) = self.rx.try_recv() {
            take(self, m);
        }
        Some(cuts)
    }

    fn note(&self, msg: &str) {
        eprintln!("{}: {msg}", self.name);
    }
}

/// The keeper: opens the client and keeps it, until stopped.
fn keep(mut k: Keeper) {
    let mut away_said = false;
    while !k.stopping() {
        match Session::open(&mut k) {
            Ok(s) => {
                away_said = false;
                s.run(&mut k);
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

type Active = jack::AsyncClient<Notify<Status>, Handler>;

struct Session {
    active: Active,
    notices: Arc<Notices<Status>>,
}

impl Session {
    fn open(k: &mut Keeper) -> io::Result<Session> {
        let client = jack_client::open(&k.name)?;
        let reg = |name: &str| {
            client
                .register_port(name, AudioIn::default())
                .map_err(|e| io::Error::other(format!("{name}: {e}")))
        };
        let ins = k.inputs.iter().map(|i| reg(i)).collect::<io::Result<Vec<_>>>()?;
        let rate = client.sample_rate();
        let slots = k.inputs.len() * (k.seconds * rate as f64).ceil() as usize;
        let (prod, cons) = rtrb::RingBuffer::new(slots);
        lock_memory(|m| k.note(m));
        let notices = Notices::new(k.status.clone());
        let handler = Handler { ins, prod, status: k.status.clone() };
        let period = client.buffer_size();
        let active = client
            .activate_async(Notify(notices.clone()), handler)
            .map_err(|e| io::Error::other(format!("can't activate the client: {e}")))?;
        k.status.rate.store(rate, Ordering::Relaxed);
        k.status.period.store(period, Ordering::Relaxed);
        k.status.session.fetch_add(1, Ordering::Release);
        let _ = k.rings.send(cons);
        k.status.attached.store(true, Ordering::Release);
        k.note(&format!("attached to JACK: {rate} Hz, {period} frames"));
        Ok(Session { active, notices })
    }

    /// Keeps the client until it's stopped or JACK goes away.
    fn run(self, k: &mut Keeper) {
        let mut seen = u64::MAX;
        let mut cuts: Vec<(String, String)> = Vec::new();
        let mut dirty = true;
        loop {
            if k.stopping() {
                k.status.attached.store(false, Ordering::Release);
                if let Ok((c, _, _)) = self.active.deactivate() {
                    drop(c);
                }
                return;
            }
            if self.notices.shut.load(Ordering::Acquire) {
                k.status.attached.store(false, Ordering::Release);
                k.note("JACK went away; waiting for it to come back");
                // The server is gone: closing would wait on it.
                std::mem::forget(self.active);
                return;
            }
            let g = self.notices.graph.load(Ordering::Acquire);
            if g != seen || dirty {
                seen = g;
                dirty = false;
                let mut graph = JackGraph(self.active.as_client());
                for line in reconcile(&mut graph, &k.links, &cuts) {
                    k.note(&line);
                }
                cuts.clear();
            }
            if let Some(c) = k.wait(TICK) {
                cuts.extend(c);
                dirty = true;
            }
        }
    }
}

/// The process callback: every input's buffer, interleaved, pushed whole into the ring or not
/// at all. Nothing here allocates, locks or blocks.
struct Handler {
    ins: Vec<Port<AudioIn>>,
    prod: rtrb::Producer<f32>,
    status: Arc<Status>,
}

impl jack::ProcessHandler for Handler {
    fn process(&mut self, _: &jack::Client, ps: &ProcessScope) -> Control {
        let ch = self.ins.len();
        let n = ps.n_frames() as usize;
        if self.prod.slots() >= ch * n {
            if let Ok(mut chunk) = self.prod.write_chunk(ch * n) {
                let (a, b) = chunk.as_mut_slices();
                // The chunk is a whole number of frames on either side of the ring's end.
                let fa = a.len() / ch;
                for (c, port) in self.ins.iter().enumerate() {
                    let s = port.as_slice(ps);
                    let s = &s[..n.min(s.len())];
                    let (sa, sb) = s.split_at(fa.min(s.len()));
                    for (d, v) in a.iter_mut().skip(c).step_by(ch).zip(sa) {
                        *d = *v;
                    }
                    for (d, v) in b.iter_mut().skip(c).step_by(ch).zip(sb) {
                        *d = *v;
                    }
                }
                chunk.commit_all();
            }
        } else {
            self.status.dropped.fetch_add(n as u64, Ordering::Release);
        }
        Control::Continue
    }
}
