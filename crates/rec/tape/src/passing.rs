//! The tape going by while the deck winds (`docs/screen.md`, "The meters on REW and FF"): each
//! track's level, read from the take, for its meter. None of it is heard.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};

use rec_log::Log;
use rec_project::{Error, Take};

use crate::{Loader, Tape};

/// The frames read at a time.
const CHUNK: usize = 4096;
/// Slices of a stretch too long to read whole. Few, so that a spinning disk keeps up.
const SLICES: i64 = 4;
const SILENCE_DB: f64 = -120.0;

/// Reads the levels of the tape going by, as it plays back (fades and all): on a reader of its
/// own, never the one recording. It loads the take afresh at each wind.
pub struct Passing {
    loader: Arc<Loader>,
    /// The engine's tracks' slots in the takes.
    slots: Vec<usize>,
    /// The longest stretch read whole: a second. A longer one, as a jump across the tape makes,
    /// is read in [`SLICES`] short slices spread over it: true levels, but not every peak.
    whole: i64,
    take: Option<Take>,
    buf: Vec<f32>,
    log: Arc<Log>,
    /// A read failed in this wind; said once.
    bad: bool,
}

impl Passing {
    pub fn new(tape: &Tape, log: Arc<Log>) -> Passing {
        let (slots, rate) = {
            let s = tape.lock();
            (s.slots.clone(), s.rate)
        };
        Passing {
            loader: tape.loader.clone(),
            slots,
            whole: rate as i64,
            take: None,
            buf: vec![0.0; CHUNK],
            log,
            bad: false,
        }
    }

    /// Raises peaks (linear, one a track) to what's on take between from and to, whichever way
    /// it went by. What can't be read is left as it was.
    pub fn read(&mut self, take: u32, from: i64, to: i64, peaks: &mut [f32]) {
        if let Err(e) = self.try_read(take, from, to, peaks)
            && !std::mem::replace(&mut self.bad, true)
        {
            self.log.warn(format!("can't show take{take:02}'s levels: {e}"));
        }
    }

    fn try_read(&mut self, take: u32, from: i64, to: i64, peaks: &mut [f32]) -> Result<(), Error> {
        if self.take.as_ref().is_none_or(|t| t.id != take) {
            self.close();
            self.take = Some((self.loader)(take)?);
        }
        let tk = self.take.as_mut().unwrap();
        let (a, b) = (from.min(to).max(0), from.max(to));
        let chunk = CHUNK as i64;
        let (first, step, until) = if b - a <= self.whole {
            (a, chunk, b)
        } else {
            let step = (b - a) / SLICES;
            (a + (step - chunk) / 2, step, b)
        };
        for (&slot, peak) in self.slots.iter().zip(peaks) {
            let mut at = first;
            while at < until {
                let buf = &mut self.buf[..chunk.min(until - at) as usize];
                tk.read(slot, at, buf)?;
                *peak = buf.iter().fold(*peak, |p, v| p.max(v.abs()));
                at += step;
            }
        }
        Ok(())
    }

    /// The wind is over: its files are closed.
    pub fn rest(&mut self) {
        self.close();
        self.bad = false;
    }

    fn close(&mut self) {
        if let Some(mut t) = self.take.take() {
            let _ = t.close();
        }
    }
}

/// A [`Passing`] on a thread of its own, for a backend that mustn't wait for the disk. Its levels
/// come a moment after the tape; if the disk is slow, the stretches it's behind by become one.
pub struct PassingThread {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// The deck is winding.
    on: bool,
}

#[derive(Default)]
struct Shared {
    want: Mutex<Want>,
    wake: Condvar,
}

#[derive(Default)]
struct Want {
    /// The take, and the stretch of it that has gone by and isn't read yet.
    span: Option<(u32, i64, i64)>,
    /// The winds that are over: levels read for one of them are let go, and its files closed.
    over: u64,
    stop: bool,
    /// Each track's peak since they were last taken, linear.
    peaks: Vec<f32>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Want> {
        self.want.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl PassingThread {
    pub fn start(tape: &Tape, log: Arc<Log>) -> PassingThread {
        let mut reader = Passing::new(tape, log);
        let shared = Arc::new(Shared::default());
        shared.lock().peaks = vec![0.0; reader.slots.len()];
        let its = shared.clone();
        let thread = thread::spawn(move || run(&its, &mut reader));
        PassingThread { shared, thread: Some(thread), on: false }
    }

    /// The tape went from from to to.
    pub fn wound(&mut self, take: u32, from: i64, to: i64) {
        self.on = true;
        let mut w = self.shared.lock();
        w.span = match w.span {
            Some((t, a, _)) if t == take => Some((take, a, to)),
            _ => Some((take, from, to)),
        };
        self.shared.wake.notify_one();
    }

    /// Track by track, the peak in dBFS of what's been read since the last call.
    pub fn take_peaks(&mut self, peaks: &mut [f64]) {
        let mut w = self.shared.lock();
        for (p, v) in peaks.iter_mut().zip(&mut w.peaks) {
            let v = std::mem::take(v);
            *p = if v > 0.0 { (20.0 * (v as f64).log10()).max(SILENCE_DB) } else { SILENCE_DB };
        }
    }

    /// The deck isn't winding. Cheap to say again at every block.
    pub fn rest(&mut self) {
        if !std::mem::take(&mut self.on) {
            return;
        }
        let mut w = self.shared.lock();
        w.over += 1;
        w.span = None;
        w.peaks.fill(0.0);
        self.shared.wake.notify_one();
    }
}

impl Drop for PassingThread {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.wake.notify_one();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run(shared: &Shared, reader: &mut Passing) {
    let mut peaks = vec![0.0f32; reader.slots.len()];
    let mut over = 0;
    let mut w = shared.lock();
    while !w.stop {
        if w.over != over {
            over = w.over;
            drop(w);
            reader.rest();
            w = shared.lock();
        } else if let Some((take, from, to)) = w.span.take() {
            drop(w);
            peaks.fill(0.0);
            reader.read(take, from, to, &mut peaks);
            w = shared.lock();
            if w.over == over {
                for (p, &v) in w.peaks.iter_mut().zip(&peaks) {
                    *p = p.max(v);
                }
            }
        } else {
            w = shared.wake.wait(w).unwrap_or_else(|e| e.into_inner());
        }
    }
}
