//! `--sim`: no JACK. A fake graph (an interface's eight outputs, the mixer's sixteen LIVE
//! inputs, Dexter's sixteen tracks), and the same player run on a timer at 48 kHz in periods of
//! 512, its output going nowhere but its meters. For showing a page without an interface, and
//! for the tests. place's (`VENDORED.md`).

use std::collections::BTreeSet;
use std::io;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use crate::{
    AUDIO_IN, Graph, Keeper, MIDI_IN, MIDI_OUT, MOVES, Move, OUT, Player, PortInfo, Position, pair, reconcile,
};

pub const RATE: u32 = 48_000;
pub const PERIOD: usize = 512;
/// The simulated graph's one MIDI source. Nothing ever comes from it.
const KEYBOARD: &str = "system:midi_capture_1";
/// The simulated graph's one place for MIDI to go.
const SYNTH: &str = "system:midi_playback_1";
/// What can be plugged into the audio input. Nothing is ever heard from them.
const CAPTURES: [&str; 2] = ["system:capture_1", "system:capture_2"];

/// The simulated graph's ports that take audio in.
fn studio() -> Vec<PortInfo> {
    let mut p = Vec::new();
    for i in 1..=8 {
        p.push(PortInfo { name: format!("system:playback_{i}"), physical: true });
    }
    for i in 1..=16 {
        p.push(PortInfo { name: format!("mixer:live_{i:02}"), physical: false });
        p.push(PortInfo { name: format!("dexter:in_{i:02}"), physical: false });
    }
    p
}

struct SimGraph {
    ports: BTreeSet<String>,
    links: BTreeSet<(String, String)>,
}

impl Graph for SimGraph {
    fn exists(&self, port: &str) -> bool {
        self.ports.contains(port)
    }

    fn connected(&self, from: &str, to: &str) -> bool {
        self.links.contains(&(from.to_string(), to.to_string()))
    }

    fn connect(&mut self, from: &str, to: &str) -> io::Result<()> {
        self.links.insert((from.to_string(), to.to_string()));
        Ok(())
    }

    fn disconnect(&mut self, from: &str, to: &str) {
        self.links.remove(&(from.to_string(), to.to_string()));
    }
}

/// The keeper, for `--sim`.
pub(crate) fn keep<P: Player>(mut k: Keeper<P>) {
    let others = studio();
    k.status.set_ports(others.clone());
    k.status.rate.store(RATE, Ordering::Relaxed);
    k.status.period.store(PERIOD as u32, Ordering::Relaxed);
    let mut ports: BTreeSet<String> = others.into_iter().map(|p| p.name).collect();
    for o in OUT.iter().copied().chain(k.more.outs.iter().map(String::as_str)) {
        ports.insert(format!("{}:{o}", k.name));
    }
    if k.more.midi_out {
        k.status.set_sinks(vec![SYNTH.to_string()]);
        ports.insert(SYNTH.to_string());
        ports.insert(format!("{}:{MIDI_OUT}", k.name));
    }
    if k.inputs.midi {
        k.status.set_sources(vec![KEYBOARD.to_string()]);
        ports.insert(KEYBOARD.to_string());
        ports.insert(format!("{}:{MIDI_IN}", k.name));
    }
    if P::AUDIO_IN {
        k.status.set_feeds(CAPTURES.map(String::from).to_vec());
        ports.extend(CAPTURES.map(String::from));
        ports.insert(format!("{}:{AUDIO_IN}", k.name));
    }
    let mut graph = SimGraph { ports, links: BTreeSet::new() };
    let mut player = (k.make)(RATE);
    player.frames(PERIOD as u32);
    let (mut rt, mut handle) = pair(player, k.inputs, k.more.midi_out);
    let mut at = Position::default();
    let mut extra = vec![0.0f32; PERIOD];
    k.status.attached.store(true, Ordering::Release);
    k.note(&format!("simulating JACK: {RATE} Hz, {PERIOD} frames"));
    let (mut l, mut r) = (vec![0.0f32; PERIOD], vec![0.0f32; PERIOD]);
    let mut cuts = Vec::new();
    let mut dirty = true;
    let period = Duration::from_secs_f64(PERIOD as f64 / RATE as f64);
    let mut next = Instant::now();
    while !k.stopping() {
        if let Some(c) = k.wait(Duration::ZERO) {
            cuts.extend(c);
            dirty = true;
        }
        if dirty {
            dirty = false;
            for line in reconcile(&mut graph, &k.links, &cuts) {
                k.note(&line);
            }
            cuts.clear();
            let me = format!("{}:{AUDIO_IN}", k.name);
            k.status.fed.store(graph.links.iter().any(|(_, to)| *to == me), Ordering::Release);
        }
        k.forward(&mut handle);
        if let Some(reply) = k.asked.take() {
            // No one else to have it.
            if k.status.master.swap(k.master, Ordering::AcqRel) != k.master {
                rt.player.mastering(k.master);
            }
            let _ = reply.send(true);
        }
        if k.more.transport {
            if !k.status.master.load(Ordering::Acquire) {
                at.bbt = None;
            }
            rt.player.position(at);
        }
        rt.period(None, &mut l, &mut r);
        for i in 0..k.more.outs.len() {
            extra.fill(0.0);
            rt.player.extra(i, &mut extra);
        }
        if k.more.transport {
            if at.rolling {
                at.frame = at.frame.wrapping_add(PERIOD as u32);
            }
            for _ in 0..MOVES {
                match rt.player.moves() {
                    Some(Move::Start) => at.rolling = true,
                    Some(Move::Stop) => at.rolling = false,
                    Some(Move::Locate(frame)) => at.frame = frame,
                    None => break,
                }
            }
        }
        if k.status.master.load(Ordering::Acquire) {
            at.bbt = rt.player.bbt(at.frame);
        }
        next += period;
        let now = Instant::now();
        if next > now {
            std::thread::sleep(next - now);
        } else if now - next > Duration::from_millis(200) {
            next = now; // fell behind (a suspended machine): don't race to catch up
        }
    }
    k.status.attached.store(false, Ordering::Release);
}
