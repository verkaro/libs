//! MIDI's round trip through a cable from an interface's out to its in, on a running jackd:
//! how late each message comes back, and how much that varies. Written for midl, 2026-12-14.
//!
//! ```sh
//! cargo run --release -p jack-midi --example loopback -- \
//!     system:midi_playback_1 system:midi_capture_1 [messages]
//! ```
//!
//! Messages go at scattered places in the period, so the period's edges are tried too. The
//! figure is both ways added: it can't say how much is the way out and how much the way in.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use core_midi::Batch;
use jack_midi::{Client, Period, Process};

/// Each message's number is its two data bytes.
const MOST: usize = 128 * 128;
/// Poly pressure on channel 16: nothing sounds if it strays.
const STATUS: u8 = 0xAF;

/// The frame each was sent at and came back at, plus one; 0 for not yet.
struct Times {
    sent: Vec<AtomicU64>,
    back: Vec<AtomicU64>,
}

struct Probe {
    times: Arc<Times>,
    count: usize,
    next: usize,
    due: u64,
    seed: u64,
}

impl Process for Probe {
    fn process(&mut self, p: Period, input: &Batch, output: &mut Batch) {
        for e in input.iter() {
            if let [STATUS, lo, hi] = *e.bytes {
                let id = usize::from(lo) | usize::from(hi) << 7;
                self.times.back[id].store(p.start + u64::from(e.frame) + 1, Ordering::Release);
            }
        }
        // Half a second for the connections to be made, then one every 20 to 30 ms.
        self.due = self.due.max(u64::from(p.rate) / 2);
        while self.next < self.count && self.due < p.start + u64::from(p.frames) {
            let at = self.due.max(p.start);
            let id = self.next;
            self.times.sent[id].store(at + 1, Ordering::Release);
            output.push(0, (at - p.start) as u32, &[STATUS, (id & 0x7F) as u8, (id >> 7) as u8]);
            self.next += 1;
            self.seed = self.seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            self.due = at + u64::from(p.rate) / 50 + (self.seed >> 33) % (u64::from(p.rate) / 100);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [to, from, rest @ ..] = &args[..] else {
        eprintln!("usage: loopback <playback port> <capture port> [messages]");
        std::process::exit(2);
    };
    let count = rest.first().and_then(|n| n.parse().ok()).unwrap_or(1000).min(MOST);
    let zeros = || (0..MOST).map(|_| AtomicU64::new(0)).collect();
    let times = Arc::new(Times { sent: zeros(), back: zeros() });
    let name = "loopback";
    let links = [(format!("{name}:out"), to.clone()), (from.clone(), format!("{name}:in"))];
    let t = times.clone();
    let client = Client::jack(name, &["in"], &["out"], links.into(), move |_| Probe {
        times: t.clone(),
        count,
        next: 0,
        due: 0,
        seed: 1,
    });
    // Long enough for them all, and a second more for the last.
    let start = Instant::now();
    let long = Duration::from_millis(30 * count as u64 + 1500);
    while start.elapsed() < long {
        std::thread::sleep(Duration::from_millis(100));
    }
    let status = client.status();
    let rate = f64::from(status.rate.load(Ordering::Relaxed));
    let period = status.period.load(Ordering::Relaxed);
    let (xruns, lost) = (status.xruns.load(Ordering::Relaxed), status.lost.load(Ordering::Relaxed));
    client.stop();

    let load = |a: &AtomicU64| a.load(Ordering::Acquire);
    let sent = times.sent.iter().filter(|a| load(a) > 0).count();
    let mut trips: Vec<i64> = (0..MOST)
        .filter(|&i| load(&times.sent[i]) > 0 && load(&times.back[i]) > 0)
        .map(|i| load(&times.back[i]) as i64 - load(&times.sent[i]) as i64)
        .collect();
    println!("{rate} Hz, period {period}: sent {sent}, back {}, xruns {xruns}, lost {lost}", trips.len());
    if trips.is_empty() {
        std::process::exit(1);
    }
    trips.sort_unstable();
    let ms = |f: f64| f * 1000.0 / rate;
    let n = trips.len();
    let mean = trips.iter().sum::<i64>() as f64 / n as f64;
    let spread = (trips.iter().map(|&t| (t as f64 - mean).powi(2)).sum::<f64>() / n as f64).sqrt();
    let at = |q: f64| trips[((n - 1) as f64 * q).round() as usize];
    let show = |what: &str, f: f64| println!("  {what:<22}{:>8.3} ms {f:>8.1} frames", ms(f));
    show("round trip, least", trips[0] as f64);
    show("middle", at(0.5) as f64);
    show("most", trips[n - 1] as f64);
    show("most less least", (trips[n - 1] - trips[0]) as f64);
    show("standard deviation", spread);
    let middle = at(0.5);
    let mut off: Vec<i64> = trips.iter().map(|t| (t - middle).abs()).collect();
    off.sort_unstable();
    show("99 in 100 within", off[((n - 1) as f64 * 0.99).round() as usize] as f64);
    let never: Vec<String> = (0..MOST)
        .filter(|&i| load(&times.sent[i]) > 0 && load(&times.back[i]) == 0)
        .map(|i| i.to_string())
        .collect();
    if !never.is_empty() {
        println!("  never came back: {}", never.join(" "));
    }
}
