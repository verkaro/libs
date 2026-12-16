//! What every JACK client in the suite does alike, in one place (Warren, 2026-11-12, when
//! `analyze-bench` made a third client): opening the client on the server `JACK_DEFAULT_SERVER`
//! names, never starting jackd; locking memory; JACK's notices counted or flagged for the thread
//! that keeps the client; and the wanted connections kept. Written here, from the copies
//! `jack-play` and `jack-record` each had.

use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use jack::{ClientOptions, Control, PortFlags, TransportState};

mod timebase;

pub use timebase::{Ruler, release_timebase, take_timebase};

#[cfg(test)]
mod tests;

/// The client `name`, exactly, on the running server, never starting one. `Err` says why in
/// words: no jackd, another client of the name, or JACK's own reason.
pub fn open(name: &str) -> io::Result<jack::Client> {
    let opts = ClientOptions::NO_START_SERVER | ClientOptions::USE_EXACT_NAME;
    match jack::Client::new(name, opts) {
        Ok((c, _)) => Ok(c),
        Err(e) => Err(io::Error::other(why_not(name, &e.to_string()))),
    }
}

/// Why the client couldn't be opened, in words.
fn why_not(name: &str, e: &str) -> String {
    // jack2 doesn't say a taken exact name was the reason, so ask who's there.
    let probe = jack::Client::new(&format!("{name}-probe"), ClientOptions::NO_START_SERVER);
    if let Ok((p, _)) = probe {
        let mine = format!("^{name}:");
        if !p.ports(Some(&mine), None, PortFlags::empty()).is_empty() {
            return format!("another {name} is running on this JACK server");
        }
        return format!("can't open the JACK client ({e})");
    }
    "is jackd running?".into()
}

/// Locks the process's memory so far, the callback's included, where the limit allows. The
/// first time it can't, in this process, `note` is told why.
pub fn lock_memory(note: impl FnOnce(&str)) {
    static SAID: AtomicBool = AtomicBool::new(false);
    // SAFETY: mlockall only changes how the process's pages are kept.
    let locked = unsafe { libc::mlockall(libc::MCL_CURRENT) } == 0;
    if !locked && !SAID.swap(true, Ordering::Relaxed) {
        note("couldn't lock memory (ulimit -l); an xrun is likelier under memory pressure");
    }
}

/// Where a client's xruns and rate are kept, for its notices to count into.
pub trait Counts: Send + Sync + 'static {
    fn xrun(&self);
    fn rate(&self, rate: u32);
}

/// What JACK's notices leave for the thread that keeps the client: counted or flagged only,
/// since calling JACK from a notification can deadlock.
pub struct Notices<S> {
    pub status: Arc<S>,
    /// Moves whenever a client, a port or a connection comes or goes.
    pub graph: AtomicU64,
    /// JACK went away.
    pub shut: AtomicBool,
}

impl<S> Notices<S> {
    pub fn new(status: Arc<S>) -> Arc<Notices<S>> {
        Arc::new(Notices { status, graph: AtomicU64::new(0), shut: AtomicBool::new(false) })
    }
}

/// The notification handler: hands JACK's notices to [`Notices`].
pub struct Notify<S>(pub Arc<Notices<S>>);

impl<S> Notify<S> {
    fn bump(&self) {
        self.0.graph.fetch_add(1, Ordering::Release);
    }
}

impl<S: Counts> jack::NotificationHandler for Notify<S> {
    fn xrun(&mut self, _: &jack::Client) -> Control {
        self.0.status.xrun();
        Control::Continue
    }

    unsafe fn shutdown(&mut self, _: jack::ClientStatus, _: &str) {
        self.0.shut.store(true, Ordering::Release);
    }

    fn client_registration(&mut self, _: &jack::Client, _: &str, _: bool) {
        self.bump();
    }

    fn port_registration(&mut self, _: &jack::Client, _: jack::PortId, _: bool) {
        self.bump();
    }

    fn port_rename(&mut self, _: &jack::Client, _: jack::PortId, _: &str, _: &str) -> Control {
        self.bump();
        Control::Continue
    }

    fn ports_connected(&mut self, _: &jack::Client, _: jack::PortId, _: jack::PortId, _: bool) {
        self.bump();
    }

    fn sample_rate(&mut self, _: &jack::Client, rate: jack::Frames) -> Control {
        self.0.status.rate(rate);
        Control::Continue
    }
}

/// Where JACK's transport says the bar and beat are, when its timebase master says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bbt {
    /// From 1.
    pub bar: u32,
    /// Of the bar, from 1.
    pub beat: u32,
    pub tick: u32,
    pub ticks_per_beat: f64,
    pub beats_per_bar: f32,
    /// The note a beat is: 4 a quarter.
    pub beat_type: f32,
    /// In beats of `beat_type` a minute.
    pub bpm: f64,
    /// Ticks from the top to this bar's first beat.
    pub bar_start_tick: f64,
}

/// JACK's transport at a period's first frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Position {
    pub rolling: bool,
    /// About to roll, held at `frame` until every client is ready. Neither this nor `rolling`
    /// is stopped.
    pub starting: bool,
    /// In frames: 32 bits, as JACK has it.
    pub frame: u32,
    /// `None` with no timebase master, or one that says something that can't be.
    pub bbt: Option<Bbt>,
}

/// Where the transport is. It reads only, and may be asked on JACK's thread.
pub fn position(client: &jack::Client) -> Option<Position> {
    let t = client.transport().query().ok()?;
    Some(Position {
        rolling: t.state == TransportState::Rolling,
        starting: t.state == TransportState::Starting,
        frame: t.pos.frame(),
        bbt: t.pos.bbt().and_then(bbt),
    })
}

/// What a master said, if it can be worked with: a tempo of nothing or of no number can't, and
/// `jack`'s own check lets both by.
fn bbt(b: jack::TransportBBT) -> Option<Bbt> {
    let sound = |v: f64| v.is_finite() && v > 0.0;
    let measures = [b.bpm, b.ticks_per_beat, f64::from(b.sig_num), f64::from(b.sig_denom)];
    (b.bar >= 1 && b.beat >= 1 && measures.into_iter().all(sound)).then_some(Bbt {
        bar: b.bar as u32,
        beat: b.beat as u32,
        tick: b.tick as u32,
        ticks_per_beat: b.ticks_per_beat,
        beats_per_bar: b.sig_num,
        beat_type: b.sig_denom,
        bpm: b.bpm,
        bar_start_tick: b.bar_start_tick,
    })
}

/// A graph of ports and connections, JACK's or a simulation's.
pub trait Graph {
    fn exists(&self, port: &str) -> bool;
    fn connected(&self, from: &str, to: &str) -> bool;
    fn connect(&mut self, from: &str, to: &str) -> io::Result<()>;
    fn disconnect(&mut self, from: &str, to: &str);
}

/// JACK's graph, through a client.
pub struct JackGraph<'a>(pub &'a jack::Client);

impl Graph for JackGraph<'_> {
    fn exists(&self, port: &str) -> bool {
        self.0.port_by_name(port).is_some()
    }

    fn connected(&self, from: &str, to: &str) -> bool {
        self.0.port_by_name(from).is_some_and(|p| p.is_connected_to(to).unwrap_or(false))
    }

    fn connect(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.0.connect_ports_by_name(from, to).map_err(io::Error::other)
    }

    fn disconnect(&mut self, from: &str, to: &str) {
        let _ = self.0.disconnect_ports_by_name(from, to);
    }
}

/// Cuts those in `cuts` (connections that were wanted and no longer are), never anyone else's,
/// then makes every wanted connection whose ports both exist and isn't made. So a destination
/// moved from one source to another has none for a moment, and never two. Returns what it did,
/// for the log.
pub fn reconcile(
    g: &mut dyn Graph,
    links: &BTreeSet<(String, String)>,
    cuts: &[(String, String)],
) -> Vec<String> {
    let mut said = Vec::new();
    cut(g, cuts, &mut said);
    make(g, links, &mut said);
    said
}

/// [`reconcile`] in the other order: the new are made before the old are cut, so a destination
/// moved from one source to another is never left with none between. For that moment it has two
/// sources, which JACK sums, and the step from one to the other is still a step, with no fade
/// (vkro, 2026-11-16, an expectation for a client's solo, not yet heard). Only for a tool that
/// asks: cut-first stays the default (Warren, 2026-11-25).
pub fn reconcile_make_first(
    g: &mut dyn Graph,
    links: &BTreeSet<(String, String)>,
    cuts: &[(String, String)],
) -> Vec<String> {
    let mut said = Vec::new();
    make(g, links, &mut said);
    cut(g, cuts, &mut said);
    said
}

fn cut(g: &mut dyn Graph, cuts: &[(String, String)], said: &mut Vec<String>) {
    for (a, b) in cuts {
        if g.connected(a, b) {
            g.disconnect(a, b);
            said.push(format!("cut {a} > {b}"));
        }
    }
}

fn make(g: &mut dyn Graph, links: &BTreeSet<(String, String)>, said: &mut Vec<String>) {
    for (a, b) in links {
        if g.exists(a) && g.exists(b) && !g.connected(a, b) {
            match g.connect(a, b) {
                Ok(()) => said.push(format!("connected {a} > {b}")),
                Err(e) => said.push(format!("can't connect {a} > {b}: {e}")),
            }
        }
    }
}
