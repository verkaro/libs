//! The JACK client: opening it (never starting jackd), the callback, the graph as the keeper
//! sees it, and noticing JACK going away. place's (`VENDORED.md`), its player generic.

use std::io;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use jack::{AudioIn, AudioOut, Control, MidiIn, MidiOut, Port, PortFlags, ProcessScope, RawMidi};
use jack_client::{JackGraph, Notices, Notify, lock_memory, reconcile};

use crate::{
    AUDIO_IN, Handle, Keeper, MIDI_IN, MIDI_OUT, MOVES, Move, OUT, Player, PortInfo, RETRY, Rt, Status, TICK,
    pair,
};

const AUDIO_TYPE: &str = "32 bit float mono audio";
const MIDI_TYPE: &str = "8 bit raw midi";

/// The keeper, for JACK: opens the client and keeps it, until stopped.
pub(crate) fn keep<P: Player>(mut k: Keeper<P>) {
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
                k.sleep(RETRY);
            }
        }
    }
}

type Active<P> = jack::AsyncClient<Notify<Status>, Handler<P>>;

struct Session<P: Player> {
    active: Active<P>,
    notices: Arc<Notices<Status>>,
    handle: Handle<P>,
    /// The player's [`Player::when_lost`].
    lost: Option<Box<dyn FnOnce() + Send>>,
}

impl<P: Player> Session<P> {
    fn open(k: &mut Keeper<P>) -> io::Result<Session<P>> {
        let client = jack_client::open(&k.name)?;
        let reg = |name: &str| {
            client
                .register_port(name, AudioOut::default())
                .map_err(|e| io::Error::other(format!("{name}: {e}")))
        };
        let out = [reg(OUT[0])?, reg(OUT[1])?];
        let midi = if k.inputs.midi {
            let port = client.register_port(MIDI_IN, MidiIn::default());
            Some(port.map_err(|e| io::Error::other(format!("{MIDI_IN}: {e}")))?)
        } else {
            None
        };
        let input = if P::AUDIO_IN {
            let port = client.register_port(AUDIO_IN, AudioIn::default());
            Some(port.map_err(|e| io::Error::other(format!("{AUDIO_IN}: {e}")))?)
        } else {
            None
        };
        let extra = k.more.outs.iter().map(|n| reg(n)).collect::<io::Result<Vec<_>>>()?;
        let midi_out = if k.more.midi_out {
            let port = client.register_port(MIDI_OUT, MidiOut::default());
            Some(port.map_err(|e| io::Error::other(format!("{MIDI_OUT}: {e}")))?)
        } else {
            None
        };
        k.status.fed.store(false, Ordering::Release);
        let player = (k.make)(client.sample_rate());
        let lost = player.when_lost();
        let mut player = player;
        player.frames(client.buffer_size());
        let (rt, handle) = pair(player, k.inputs, k.more.midi_out);
        let transport = k.more.transport;
        let handler = Handler { out, extra, midi, midi_out, input, transport, status: k.status.clone(), rt };
        lock_memory(|m| k.note(m));
        let notices = Notices::new(k.status.clone());
        let (rate, period) = (client.sample_rate(), client.buffer_size());
        let active = client
            .activate_async(Notify(notices.clone()), handler)
            .map_err(|e| io::Error::other(format!("can't activate the client: {e}")))?;
        k.status.rate.store(rate, Ordering::Relaxed);
        k.status.period.store(period, Ordering::Relaxed);
        k.status.attached.store(true, Ordering::Release);
        k.note(&format!("attached to JACK: {rate} Hz, {period} frames"));
        Ok(Session { active, notices, handle, lost })
    }

    /// Keeps the client until it's stopped or JACK goes away.
    fn run(mut self, k: &mut Keeper<P>) {
        let mut seen = u64::MAX;
        let mut cuts = Vec::new();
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
                if let Some(lost) = self.lost.take() {
                    lost();
                }
                k.status.attached.store(false, Ordering::Release);
                k.note("JACK went away; waiting for it to come back");
                // The server is gone: closing would wait on it.
                std::mem::forget(self.active);
                return;
            }
            k.forward(&mut self.handle);
            let load = self.active.as_client().cpu_load();
            k.status.load.store(load.to_bits(), Ordering::Relaxed);
            let g = self.notices.graph.load(Ordering::Acquire);
            if g != seen || dirty {
                seen = g;
                dirty = false;
                k.status.set_ports(graph_ports(self.active.as_client()));
                if k.inputs.midi {
                    k.status.set_sources(midi_sources(self.active.as_client()));
                }
                if k.more.midi_out {
                    k.status.set_sinks(midi_sinks(self.active.as_client()));
                }
                let outs = OUT.iter().copied().chain(k.more.outs.iter().map(String::as_str));
                k.status.latency.store(latency(self.active.as_client(), &k.name, outs), Ordering::Relaxed);
                let mut graph = JackGraph(self.active.as_client());
                for line in reconcile(&mut graph, &k.links, &cuts) {
                    k.note(&line);
                }
                cuts.clear();
                if P::AUDIO_IN {
                    let c = self.active.as_client();
                    k.status.set_feeds(audio_sources(c));
                    k.status.fed.store(fed(c, &k.name), Ordering::Release);
                }
            }
            if let Some(c) = k.wait(TICK) {
                cuts.extend(c);
                dirty = true;
            }
        }
    }
}

/// The outputs' playback latency as JACK has it, frames: the most of them.
fn latency<'a>(c: &jack::Client, me: &str, outs: impl Iterator<Item = &'a str>) -> u32 {
    outs.filter_map(|o| c.port_by_name(&format!("{me}:{o}")))
        .map(|p| p.get_latency_range(jack::LatencyType::Playback).1)
        .max()
        .unwrap_or(0)
}

/// Every audio port of the graph that takes audio in, but the client's own.
fn graph_ports(c: &jack::Client) -> Vec<PortInfo> {
    let physical = c.ports(None, Some(AUDIO_TYPE), PortFlags::IS_PHYSICAL);
    let mine = format!("{}:", c.name());
    c.ports(None, Some(AUDIO_TYPE), PortFlags::IS_INPUT)
        .into_iter()
        .filter(|n| !n.starts_with(&mine))
        .map(|n| PortInfo { physical: physical.contains(&n), name: n })
        .collect()
}

/// Every audio port of the graph that audio comes out of, but the client's own.
fn audio_sources(c: &jack::Client) -> Vec<String> {
    let mine = format!("{}:", c.name());
    c.ports(None, Some(AUDIO_TYPE), PortFlags::IS_OUTPUT)
        .into_iter()
        .filter(|n| !n.starts_with(&mine))
        .collect()
}

/// Whether anything is connected to the audio input.
fn fed(c: &jack::Client, me: &str) -> bool {
    c.port_by_name(&format!("{me}:{AUDIO_IN}")).and_then(|p| p.connected_count().ok()).is_some_and(|n| n > 0)
}

/// Every MIDI port of the graph that MIDI comes out of, but the client's own.
fn midi_sources(c: &jack::Client) -> Vec<String> {
    let mine = format!("{}:", c.name());
    c.ports(None, Some(MIDI_TYPE), PortFlags::IS_OUTPUT)
        .into_iter()
        .filter(|n| !n.starts_with(&mine))
        .collect()
}

/// Every MIDI port of the graph that MIDI goes into, but the client's own.
fn midi_sinks(c: &jack::Client) -> Vec<String> {
    let mine = format!("{}:", c.name());
    c.ports(None, Some(MIDI_TYPE), PortFlags::IS_INPUT)
        .into_iter()
        .filter(|n| !n.starts_with(&mine))
        .collect()
}

/// The process callback: the MIDI input's messages, the audio input and the outputs' buffers,
/// handed to the player, and what it says of MIDI and the transport taken from it.
struct Handler<P: Player> {
    out: [Port<AudioOut>; 2],
    extra: Vec<Port<AudioOut>>,
    midi: Option<Port<MidiIn>>,
    midi_out: Option<Port<MidiOut>>,
    transport: bool,
    input: Option<Port<AudioIn>>,
    status: Arc<Status>,
    rt: Rt<P>,
}

impl<P: Player> jack::ProcessHandler for Handler<P> {
    fn buffer_size(&mut self, _: &jack::Client, frames: jack::Frames) -> Control {
        self.rt.player.frames(frames);
        Control::Continue
    }

    fn process(&mut self, client: &jack::Client, ps: &ProcessScope) -> Control {
        if self.transport
            && let Some(at) = jack_client::position(client)
        {
            self.rt.player.position(at);
        }
        if let Some((port, batch)) = self.midi.as_ref().zip(self.rt.midi.as_mut()) {
            batch.clear();
            for m in port.iter(ps) {
                batch.push(0, m.time, m.bytes);
            }
            batch.sort();
        }
        // Whether it's plugged in is the keeper's to find out: the graph isn't asked here.
        let fed = self.status.fed.load(Ordering::Acquire);
        let input = self.input.as_ref().filter(|_| fed).map(|p| p.as_slice(ps));
        let [l, r] = &mut self.out;
        self.rt.period(input, l.as_mut_slice(ps), r.as_mut_slice(ps));
        for (i, port) in self.extra.iter_mut().enumerate() {
            let out = port.as_mut_slice(ps);
            out.fill(0.0);
            self.rt.player.extra(i, out);
        }
        if let Some((port, batch)) = self.midi_out.as_mut().zip(self.rt.out.as_ref()) {
            // A writer clears the port's buffer, so there's one every period.
            let mut w = port.writer(ps);
            let last = ps.n_frames().saturating_sub(1);
            for e in batch.iter() {
                // One too many for the port's buffer is lost.
                let _ = w.write(&RawMidi { time: e.frame.min(last), bytes: e.bytes });
            }
        }
        if self.transport {
            for _ in 0..MOVES {
                let Some(m) = self.rt.player.moves() else { break };
                let t = client.transport();
                // An error means the client's gone, or JACK won't: nothing to do from here.
                let _ = match m {
                    Move::Start => t.start(),
                    Move::Stop => t.stop(),
                    Move::Locate(frame) => t.locate(frame),
                };
            }
        }
        Control::Continue
    }
}
