//! A JACK client of two outputs and, if asked, a MIDI input and an audio one, kept (moved into the suite from place's `crates/jack`, itself
//! scape's, `VENDORED.md`; made generic over what plays, where place's played its own engine).
//!
//! [`Audio`] runs the keeper, a thread of its own. It opens the client on the server
//! `JACK_DEFAULT_SERVER` names (never starting jackd, never opening a sound card), keeps the
//! connections it's told are wanted (made whenever both their ports exist, cut only when taken
//! out of the wanted ones, never someone else's), and opens the client again when jackd comes
//! back. Each time it opens the client it makes a [`Player`] at JACK's rate, which plays on JACK's thread:
//! what's [`Audio::send`]t reaches it through a ring, and what it's done with comes back through
//! another, to be dropped on the keeper's thread. What's sent while JACK is away is dropped:
//! nothing plays when it comes back unasked. `--sim` ([`Audio::sim`]) runs the same player on a
//! timer, with a graph of its own. A player may also say that a message supersedes ones still
//! waiting ([`Player::supersedes`]), be told when JACK goes away from under it
//! ([`Player::when_lost`]), and say the keeper's lines its own way ([`Player::say`]).
//!
//! An instrument asks for MIDI too ([`Inputs`], 2026-12-14, for solana and mogi):
//! [`Audio::jack_with`] gives the client a port, [`MIDI_IN`], and each period what arrived on it
//! is handed to [`Player::midi`], each message at its frame, before [`Player::period`]. Its
//! connections are wanted like any other, and [`Audio::midi_sources`] says what there is to
//! connect. A tool that doesn't ask has no MIDI port.
//!
//! An instrument with an external input asks for that too ([`Player::AUDIO_IN`], 2026-12-14, for
//! mogi): the client has a port, [`AUDIO_IN`], and each period [`Player::input`] is handed what
//! came in, or `None` when nothing's plugged into it, before [`Player::period`].
//! [`Audio::audio_sources`] says what there is to plug in.
//!
//! An instrument with more to say ([`More`], 2026-12-16, for belinda) asks for it at
//! [`Audio::jack_more`]: outputs of its own naming besides the two, each filled by
//! [`Player::extra`] after the period; a MIDI output, [`MIDI_OUT`], for what [`Player::midi_out`]
//! puts at the period's frames; and JACK's transport, told to [`Player::position`] before the
//! period and moved as [`Player::moves`] asks. `--sim` has a transport of its own.

use std::collections::{BTreeSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use jack_client::{Graph, reconcile};

pub use core_midi::{Batch, Event as MidiEvent};
pub use jack_client::{Bbt, Position};

mod client;
mod sim;

#[cfg(test)]
mod tests;

pub use sim::{PERIOD as SIM_PERIOD, RATE as SIM_RATE};

/// The client's outputs.
pub const OUT: [&str; 2] = ["out_L", "out_R"];
/// The client's MIDI input, when it has one ([`Inputs::midi`]).
pub const MIDI_IN: &str = "midi_in";
/// The client's audio input, when its player has one ([`Player::AUDIO_IN`]).
pub const AUDIO_IN: &str = "in";
/// The client's MIDI output, when it has one ([`More::midi_out`]).
pub const MIDI_OUT: &str = "midi_out";
/// How many MIDI messages a period can hold, and their bytes in all. More are dropped.
pub const MIDI_EVENTS: usize = 1024;
pub const MIDI_BYTES: usize = 16 * 1024;

/// What a client takes in besides what's sent to its player. Nothing, unsaid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inputs {
    /// A MIDI input, [`MIDI_IN`], handed to [`Player::midi`].
    pub midi: bool,
}
/// What a client has besides what [`Inputs`] says. Nothing, unsaid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct More {
    /// Outputs after [`OUT`], by port name, each handed to [`Player::extra`] by its place here.
    pub outs: Vec<String>,
    /// A MIDI output, [`MIDI_OUT`], filled by [`Player::midi_out`].
    pub midi_out: bool,
    /// JACK's transport: told to [`Player::position`], and moved by [`Player::moves`].
    pub transport: bool,
}

/// A request of the transport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Start,
    Stop,
    /// To a frame.
    Locate(u32),
}

/// The most [`Move`]s taken from a player in a period.
const MOVES: usize = 4;

/// How often the keeper looks at the graph, and tries JACK again while it's away.
const TICK: Duration = Duration::from_millis(100);
/// How often it tries to open the client while JACK is away.
const RETRY: Duration = Duration::from_secs(1);
/// How many messages can wait for the callback, and things done with wait to be dropped.
const RING: usize = 64;

/// What plays on JACK's thread. Its methods are called there, so none of them may allocate,
/// lock, block or make a syscall.
pub trait Player: Send + 'static {
    /// What's sent to it.
    type In: Send + 'static;
    /// What it's done with (an engine replaced), handed back to be dropped off JACK's thread.
    type Out: Send + 'static;
    /// Whether the client has an audio input, [`AUDIO_IN`], handed to [`Player::input`].
    const AUDIO_IN: bool = false;
    /// Something sent.
    fn take(&mut self, m: Self::In);
    /// What arrived on the MIDI input in the period about to be played: each message at its
    /// frame of it, in order, all on port 0. Called every period, before [`Player::period`],
    /// and only if a MIDI input was asked for ([`Inputs::midi`]); empty in `--sim`.
    fn midi(&mut self, _events: &Batch) {}
    /// What came in on the audio input in the period about to be played, or `None` when nothing
    /// is connected to it. Called every period, before [`Player::period`] and as long as it,
    /// and only if the player has one ([`Player::AUDIO_IN`]); always `None` in `--sim`.
    fn input(&mut self, _input: Option<&[f32]>) {}
    /// A period's frames, left and right (the same length).
    fn period(&mut self, l: &mut [f32], r: &mut [f32]);
    /// Something it's done with, if any.
    fn done(&mut self) -> Option<Self::Out>;

    /// The most frames a period will be from now on: said before the first, and again if JACK's
    /// period changes. It's the one method a player may allocate in, to size what it renders into.
    fn frames(&mut self, _: u32) {}

    // These four only for a client that asked for them ([`More`]).

    /// The transport at the first frame of the period about to be played, before
    /// [`Player::period`].
    fn position(&mut self, _: Position) {}
    /// The output [`More::outs`]`[port]`'s frames of the period just played: as long as it, and
    /// silent unless written. Called for each in turn, after [`Player::period`].
    fn extra(&mut self, _port: usize, _out: &mut [f32]) {}
    /// What goes out on the MIDI output in the period just played: each message pushed with its
    /// frame of it, in any order, the port ignored. `out` comes empty, and holds
    /// [`MIDI_EVENTS`].
    fn midi_out(&mut self, _out: &mut Batch) {}
    /// A request of the transport, asked after the period until there's none (four at most, the
    /// rest next period). JACK acts on it a period or two later.
    fn moves(&mut self) -> Option<Move> {
        None
    }

    /// Where bar and beat are at `frame`, asked while this client is JACK's timebase master
    /// ([`Audio::timebase`]), after the period, for the next one's first frame.
    fn bbt(&mut self, _frame: u32) -> Option<Bbt> {
        None
    }

    /// Whether this client is the timebase master, said before the first period it changes for,
    /// so that its own word isn't taken for another's.
    fn mastering(&mut self, _: bool) {}

    // The three below are not called on JACK's thread.

    /// Whether `new`, just sent, takes the place of `waiting`, sent before it and not yet handed
    /// to the player: if so `waiting` is dropped, on the keeper's thread. By default nothing is,
    /// and every message arrives, in order.
    fn supersedes(_new: &Self::In, _waiting: &Self::In) -> bool {
        false
    }

    /// Asked of each new player before it plays: what to do if JACK goes away from under it,
    /// since the player can't be reached then. It's run on the keeper's thread, before
    /// [`Audio::attached`] says false. Not run when the client is closed by [`Audio::stop`].
    fn when_lost(&self) -> Option<Box<dyn FnOnce() + Send>> {
        None
    }

    /// Says a line of the keeper's, on stderr: under the client's name, unless the tool's own is
    /// another.
    fn say(client: &str, line: &str) {
        eprintln!("{client}: {line}");
    }
}

/// A port of the graph that takes audio in, other than the client's own: somewhere the outputs
/// can go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PortInfo {
    /// The full name, `system:playback_1`.
    pub name: String,
    /// A sound card's.
    pub physical: bool,
}

/// What the keeper and the rest share.
#[derive(Default)]
pub struct Status {
    /// The client is open and running.
    pub attached: AtomicBool,
    pub rate: AtomicU32,
    pub period: AtomicU32,
    /// How long after a period's written it's heard: the outputs' playback latency, frames (the
    /// most of the two; 0 simulated, or connected nowhere).
    pub latency: AtomicU32,
    /// xruns since it started.
    pub xruns: AtomicU64,
    /// JACK's DSP load, percent, as an `f32`'s bits ([`Audio::load`]). 0 simulated.
    pub load: AtomicU32,
    /// This client is JACK's timebase master.
    pub master: AtomicBool,
    /// Something's plugged into the audio input.
    pub fed: AtomicBool,
    /// Moves when the ports change, outputs', inputs' or MIDI's.
    pub ports_gen: AtomicU64,
    ports: Mutex<Vec<PortInfo>>,
    sources: Mutex<Vec<String>>,
    sinks: Mutex<Vec<String>>,
    feeds: Mutex<Vec<String>>,
}

impl jack_client::Counts for Status {
    fn xrun(&self) {
        self.xruns.fetch_add(1, Ordering::Relaxed);
    }
    fn rate(&self, rate: u32) {
        self.rate.store(rate, Ordering::Relaxed);
    }
}

impl Status {
    fn set_ports(&self, mut p: Vec<PortInfo>) {
        sort_ports(&mut p);
        let mut now = self.ports.lock().unwrap_or_else(|e| e.into_inner());
        if *now != p {
            *now = p;
            self.ports_gen.fetch_add(1, Ordering::Release);
        }
    }

    /// The ports MIDI comes out of, for a client that takes it in.
    fn set_sources(&self, p: Vec<String>) {
        self.set_names(&self.sources, p);
    }

    /// The ports MIDI goes into, for a client that sends it.
    fn set_sinks(&self, p: Vec<String>) {
        self.set_names(&self.sinks, p);
    }

    /// The ports audio comes out of, for a client with an input.
    fn set_feeds(&self, p: Vec<String>) {
        self.set_names(&self.feeds, p);
    }

    fn set_names(&self, list: &Mutex<Vec<String>>, mut p: Vec<String>) {
        p.sort_by_cached_key(|n| natural(n));
        let mut now = list.lock().unwrap_or_else(|e| e.into_inner());
        if *now != p {
            *now = p;
            self.ports_gen.fetch_add(1, Ordering::Release);
        }
    }
}

/// The sound card's first, then the mixer's, then Dexter's, then the rest; by name within each,
/// numbers in order (`playback_2` before `playback_10`).
pub fn sort_ports(p: &mut [PortInfo]) {
    p.sort_by_cached_key(|i| {
        let rank = if i.physical {
            0
        } else if i.name.starts_with("mixer:") {
            1
        } else if i.name.starts_with("dexter:") {
            2
        } else {
            3
        };
        (rank, natural(&i.name))
    });
}

/// A name with its runs of digits padded, so they sort as numbers.
fn natural(s: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for c in s.chars().chain(std::iter::once('\0')) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            out.push_str(&format!("{digits:0>10}"));
            digits.clear();
        }
        if c != '\0' {
            out.push(c);
        }
    }
    out
}

/// The connections for each output's destinations, for a client named `me`.
pub fn links(me: &str, left: &[String], right: &[String]) -> BTreeSet<(String, String)> {
    let mut l = BTreeSet::new();
    for (out, to) in OUT.iter().zip([left, right]) {
        for d in to {
            l.insert((format!("{me}:{out}"), d.clone()));
        }
    }
    l
}

/// What the keeper is told.
enum Msg<I> {
    /// The connections wanted, each from a port to a port, by full name.
    Links(BTreeSet<(String, String)>),
    /// For the player.
    Play(I),
    /// To be the timebase master or not, and where to say whether it's so.
    Timebase(bool, Sender<bool>),
}

/// The audio, running.
pub struct Audio<P: Player> {
    status: Arc<Status>,
    tx: Sender<Msg<P::In>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl<P: Player> Audio<P> {
    /// The JACK client `name`, opened now if JACK is there, else as soon as it is; `make` makes
    /// its player each time it's opened, at JACK's rate.
    pub fn jack(
        name: &str,
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Audio<P> {
        Audio::jack_with(name, Inputs::default(), links, make)
    }

    /// [`Audio::jack`], with inputs.
    pub fn jack_with(
        name: &str,
        inputs: Inputs,
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Audio<P> {
        Audio::start(name, inputs, More::default(), links, Box::new(make), client::keep)
    }

    /// [`Audio::jack_with`], and [`More`]. The outputs are named when the client's opened, so
    /// other ones are another client.
    pub fn jack_more(
        name: &str,
        inputs: Inputs,
        more: More,
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Audio<P> {
        Audio::start(name, inputs, more, links, Box::new(make), client::keep)
    }

    /// No JACK: fake ports, the player run on a timer at [`SIM_RATE`] in periods of
    /// [`SIM_PERIOD`], its output going nowhere.
    pub fn sim(
        name: &str,
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Audio<P> {
        Audio::sim_with(name, Inputs::default(), links, make)
    }

    /// [`Audio::sim`], with inputs: a fake MIDI source to connect, and nothing ever from it.
    pub fn sim_with(
        name: &str,
        inputs: Inputs,
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Audio<P> {
        Audio::start(name, inputs, More::default(), links, Box::new(make), sim::keep)
    }

    /// [`Audio::sim_with`], and [`More`]: the extra outputs are ports of the fake graph, MIDI
    /// goes out to nothing, and the transport is one of its own, from frame 0, stopped.
    pub fn sim_more(
        name: &str,
        inputs: Inputs,
        more: More,
        links: BTreeSet<(String, String)>,
        make: impl FnMut(u32) -> P + Send + 'static,
    ) -> Audio<P> {
        Audio::start(name, inputs, more, links, Box::new(make), sim::keep)
    }

    fn start(
        name: &str,
        inputs: Inputs,
        more: More,
        links: BTreeSet<(String, String)>,
        make: Box<dyn FnMut(u32) -> P + Send>,
        keep: fn(Keeper<P>),
    ) -> Audio<P> {
        let status = Arc::new(Status::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let k = Keeper {
            name: name.to_string(),
            inputs,
            more,
            status: status.clone(),
            stop: stop.clone(),
            rx,
            links,
            waiting: VecDeque::new(),
            master: false,
            asked: None,
            make,
        };
        let thread = thread::Builder::new().name("keeper".into()).spawn(move || keep(k)).expect("a thread");
        Audio { status, tx, stop, thread: Some(thread) }
    }

    /// From now on, these connections.
    pub fn want(&self, links: BTreeSet<(String, String)>) {
        let _ = self.tx.send(Msg::Links(links));
    }

    /// For the player. Dropped while JACK is away.
    pub fn send(&self, m: P::In) {
        let _ = self.tx.send(Msg::Play(m));
    }

    /// Takes JACK's timebase, if no other client has it, or gives it up: whether it's now as
    /// asked. Waits for the answer, a second at most. A client that asked for no transport
    /// ([`More`]) can't have it. Asked for, it's taken again when JACK comes back.
    pub fn timebase(&self, want: bool) -> bool {
        let (tx, rx) = channel();
        let _ = self.tx.send(Msg::Timebase(want, tx));
        rx.recv_timeout(Duration::from_secs(1)).unwrap_or(false)
    }

    pub fn status(&self) -> &Status {
        &self.status
    }

    pub fn attached(&self) -> bool {
        self.status.attached.load(Ordering::Acquire)
    }

    pub fn rate(&self) -> u32 {
        self.status.rate.load(Ordering::Relaxed)
    }

    /// A period, frames.
    pub fn period(&self) -> u32 {
        self.status.period.load(Ordering::Relaxed)
    }

    /// How long after a period's written it's heard, frames ([`Status::latency`]).
    pub fn latency(&self) -> u32 {
        self.status.latency.load(Ordering::Relaxed)
    }

    /// Where the outputs can go (in [`sort_ports`]' order), and the number that moves when they
    /// change.
    pub fn ports(&self) -> (u64, Vec<PortInfo>) {
        let p = self.status.ports.lock().unwrap_or_else(|e| e.into_inner());
        (self.status.ports_gen.load(Ordering::Acquire), p.clone())
    }

    /// The ports MIDI comes out of, what a MIDI input can be connected from, when the client
    /// has one; [`Status::ports_gen`] moves when they change.
    pub fn midi_sources(&self) -> Vec<String> {
        self.status.sources.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The ports MIDI goes into, what a MIDI output can be connected to, when the client has
    /// one; [`Status::ports_gen`] moves when they change.
    pub fn midi_sinks(&self) -> Vec<String> {
        self.status.sinks.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The ports audio comes out of, what the audio input can be connected from, when the
    /// client has one; [`Status::ports_gen`] moves when they change.
    pub fn audio_sources(&self) -> Vec<String> {
        self.status.feeds.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether something's plugged into the audio input, as of the keeper's last look.
    pub fn fed(&self) -> bool {
        self.status.fed.load(Ordering::Acquire)
    }

    /// JACK's DSP load, percent: of the whole server, not this client alone.
    pub fn load(&self) -> f32 {
        f32::from_bits(self.status.load.load(Ordering::Relaxed))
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

impl<P: Player> Drop for Audio<P> {
    fn drop(&mut self) {
        self.halt();
    }
}

/// The player on JACK's thread, with its rings.
struct Rt<P: Player> {
    player: P,
    /// The period's MIDI, filled by the client before the period; None with no MIDI input.
    midi: Option<Batch>,
    /// The period's MIDI to go out; None with no MIDI output.
    out: Option<Batch>,
    rx: rtrb::Consumer<P::In>,
    back: rtrb::Producer<P::Out>,
    /// Done with, waiting for room in the ring back.
    held: Option<P::Out>,
}

impl<P: Player> Rt<P> {
    fn period(&mut self, input: Option<&[f32]>, l: &mut [f32], r: &mut [f32]) {
        while let Ok(m) = self.rx.pop() {
            self.player.take(m);
        }
        if let Some(midi) = &self.midi {
            self.player.midi(midi);
        }
        if P::AUDIO_IN {
            self.player.input(input);
        }
        self.player.period(l, r);
        if let Some(out) = &mut self.out {
            out.clear();
            self.player.midi_out(out);
            out.sort();
        }
        while let Some(o) = self.held.take().or_else(|| self.player.done()) {
            if let Err(rtrb::PushError::Full(o)) = self.back.push(o) {
                self.held = Some(o);
                break;
            }
        }
    }
}

/// The keeper's ends of the rings.
struct Handle<P: Player> {
    tx: rtrb::Producer<P::In>,
    back: rtrb::Consumer<P::Out>,
}

fn pair<P: Player>(player: P, inputs: Inputs, midi_out: bool) -> (Rt<P>, Handle<P>) {
    let (tx, rx) = rtrb::RingBuffer::new(RING);
    let (btx, brx) = rtrb::RingBuffer::new(RING);
    let midi = inputs.midi.then(|| Batch::with_capacity(MIDI_EVENTS, MIDI_BYTES));
    let out = midi_out.then(|| Batch::with_capacity(MIDI_EVENTS, MIDI_BYTES));
    (Rt { player, midi, out, rx, back: btx, held: None }, Handle { tx, back: brx })
}

/// The keeper's side.
struct Keeper<P: Player> {
    name: String,
    inputs: Inputs,
    more: More,
    status: Arc<Status>,
    stop: Arc<AtomicBool>,
    rx: Receiver<Msg<P::In>>,
    links: BTreeSet<(String, String)>,
    /// What's waiting for the player.
    waiting: VecDeque<P::In>,
    /// The timebase is wanted.
    master: bool,
    /// Where the answer to the last asking goes.
    asked: Option<Sender<bool>>,
    make: Box<dyn FnMut(u32) -> P + Send>,
}

impl<P: Player> Keeper<P> {
    fn stopping(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    /// Waits up to d for messages, taking all there are. Returns the cuts the new connections
    /// imply (wanted ones no longer wanted), if they changed.
    fn wait(&mut self, d: Duration) -> Option<Vec<(String, String)>> {
        let first = match self.rx.recv_timeout(d) {
            Ok(m) => m,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return None,
        };
        let mut cuts: Option<Vec<(String, String)>> = None;
        let mut take = |k: &mut Keeper<P>, m: Msg<P::In>| match m {
            Msg::Links(new) => {
                cuts.get_or_insert_default().extend(k.links.difference(&new).cloned());
                k.links = new;
            }
            Msg::Play(m) => {
                k.waiting.retain(|w| !P::supersedes(&m, w));
                k.waiting.push_back(m);
            }
            Msg::Timebase(want, reply) => {
                k.master = want && k.more.transport;
                k.asked = Some(reply);
            }
        };
        take(self, first);
        while let Ok(m) = self.rx.try_recv() {
            take(self, m);
        }
        cuts
    }

    /// Sleeps up to d, a tick at a time, unless stopping. What's sent to play meanwhile is
    /// dropped.
    fn sleep(&mut self, d: Duration) -> Vec<(String, String)> {
        let mut cuts = Vec::new();
        let mut left = d;
        while !self.stopping() && !left.is_zero() {
            let t = left.min(TICK);
            if let Some(c) = self.wait(t) {
                cuts.extend(c);
            }
            self.waiting.clear();
            // Not to be had while JACK is away: dropped, which says so.
            self.asked = None;
            left = left.saturating_sub(t);
        }
        cuts
    }

    /// Hands what's waiting to the player, and drops what it's handed back.
    fn forward(&mut self, h: &mut Handle<P>) {
        while h.back.pop().is_ok() {}
        while let Some(m) = self.waiting.pop_front() {
            if let Err(rtrb::PushError::Full(m)) = h.tx.push(m) {
                // Next tick.
                self.waiting.push_front(m);
                break;
            }
        }
    }

    /// A note on stderr, as the player says it.
    fn note(&self, msg: &str) {
        P::say(&self.name, msg);
    }
}
