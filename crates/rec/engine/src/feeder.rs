//! The feeder reads the take being played into the playback ring, ahead of the callback. It
//! loads the take afresh from the disk at every seek, as a reader of its own: the deck may be
//! recording into the same take meanwhile, and the two never share state. (A segment being
//! recorded isn't in the reader's view; that track is being recorded, not played, so it isn't
//! heard anyway.)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::Duration;

use rec_log::Log;
use rec_project::{Error, Take};

use crate::rings::Playback;
use crate::rt::{Control, PBLOCK};

#[derive(Clone, Copy, Default)]
struct Want {
    seek: u32,
    take: u32,
    pos: i64,
    on: bool,
    /// Bumped by every request.
    seq: u64,
}

/// What the backend asks of the feeder. The latest request wins.
#[derive(Default)]
pub struct Requests {
    want: Mutex<Want>,
    wake: Condvar,
}

impl Requests {
    /// Asks for seek id: playback of take from pos, or with on false a stop.
    pub fn request(&self, seek: u32, take: u32, pos: i64, on: bool) {
        let mut w = self.want.lock().unwrap_or_else(|e| e.into_inner());
        (w.seek, w.take, w.pos, w.on) = (seek, take, pos, on);
        w.seq += 1;
        self.wake.notify_one();
    }

    /// The latest request: its seek, the take, from where, and whether it plays. For a test that
    /// stands in for the callback, with no feeder.
    pub fn latest(&self) -> (u32, u32, i64, bool) {
        let w = self.want.lock().unwrap_or_else(|e| e.into_inner());
        (w.seek, w.take, w.pos, w.on)
    }
}

pub type Loader = Box<dyn Fn(u32) -> Result<Take, Error> + Send + Sync>;
pub type Maker = Box<dyn Fn(u32) -> Take + Send + Sync>;

/// Runs the feeder until stop is set.
#[allow(clippy::too_many_arguments)]
pub fn run(
    req: &Requests,
    mut out: Playback,
    ctrl: &Control,
    load: Loader,
    make: Maker,
    log: &Log,
    slots: &[usize],
    stop: &AtomicBool,
) {
    // The engine's tracks, each read from its slot in the take (hidden tracks keep theirs).
    let tracks = slots.len();
    let mut seen = 0;
    let mut cur = Want::default();
    let mut tk: Option<Take> = None;
    let mut pos = 0;
    let mut bad = false; // a read failed since the seek; said once
    let mut buf = vec![0.0f32; tracks * PBLOCK];
    while !stop.load(Ordering::Relaxed) {
        let w = *req.want.lock().unwrap_or_else(|e| e.into_inner());
        if w.seq != seen {
            seen = w.seq;
            if let Some(mut t) = tk.take() {
                let _ = t.close();
            }
            (cur, pos, bad) = (w, w.pos, false);
            // The callback fades out and cues now; the blocks follow.
            ctrl.seek(w.seek, w.on, w.pos);
            if w.on {
                tk = Some(load(w.take).unwrap_or_else(|e| {
                    // Roll on silence: the callback cues, and the deck (and any recording)
                    // waits for it.
                    log.warn(format!("can't play take{:02}: {e}", w.take));
                    make(w.take)
                }));
            }
        }
        if let (true, Some(t)) = (cur.on, tk.as_mut())
            && out.space()
        {
            for c in 0..tracks {
                let chunk = &mut buf[c * PBLOCK..(c + 1) * PBLOCK];
                if let Err(e) = t.read(slots[c], pos, chunk) {
                    if !bad {
                        log.warn(format!("can't play take{:02}: {e}", t.id));
                        bad = true;
                    }
                    chunk.fill(0.0);
                }
            }
            out.write(cur.seek, pos, &buf);
            pos += PBLOCK as i64;
            continue;
        }
        let w = req.want.lock().unwrap_or_else(|e| e.into_inner());
        if w.seq == seen {
            let _ = req.wake.wait_timeout(w, Duration::from_millis(5));
        }
    }
    ctrl.seek(cur.seek.wrapping_add(1), false, 0);
    if let Some(mut t) = tk {
        let _ = t.close();
    }
}
