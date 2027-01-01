//! The two rings between the callback and the rest: what was captured, to the drain, and what's
//! to be played, from the feeder. Each is a ring of headers beside one of samples.

use rtrb::{Consumer, Producer, RingBuffer};

use crate::rt::{BlockHeader, PBLOCK, PlayHeader, RtRings};

/// About how far ahead of the callback the feeder reads, seconds.
const PLAY_SECONDS: usize = 1;

/// How big the rings are.
#[derive(Clone, Copy, Debug)]
pub struct Sizes {
    pub tracks: usize,
    /// Inputs that aren't tracks, captured after them in the same blocks: a marker that says how long
    /// the round trip is ([`crate::tracks::Placing::arrived`]).
    pub extra: usize,
    pub rate: u32,
    /// The shortest period there can be while these are in use. A longer one always fits.
    pub shortest: u32,
    /// How much audio waits for the disk, at most.
    pub seconds: f64,
}

/// The rings, sized now: nothing is allocated once the callback runs.
pub fn rings(s: Sizes) -> (RtRings, Capture, Playback) {
    let (n, rate) = (s.tracks, s.rate);
    let inputs = n + s.extra;
    let frames = (s.seconds * rate as f64) as usize;
    let (cap_samples_p, cap_samples) = RingBuffer::new(frames * inputs);
    let (cap_headers_p, cap_headers) = RingBuffer::new(frames / (s.shortest as usize).max(16) + 8);
    let blocks = PLAY_SECONDS * rate as usize / PBLOCK + 2;
    let (play_samples, play_samples_c) = RingBuffer::new(blocks * PBLOCK * n);
    let (play_headers, play_headers_c) = RingBuffer::new(blocks);
    let rt = RtRings {
        cap_headers: cap_headers_p,
        cap_samples: cap_samples_p,
        play_headers: play_headers_c,
        play_samples: play_samples_c,
    };
    let capture = Capture { headers: cap_headers, samples: cap_samples, capacity: frames * inputs, inputs };
    (rt, capture, Playback { headers: play_headers, samples: play_samples, tracks: n })
}

/// The drain's end of the capture ring.
pub struct Capture {
    pub headers: Consumer<BlockHeader>,
    pub samples: Consumer<f32>,
    /// The sample ring's size, for the fill readout.
    pub capacity: usize,
    /// The tracks, and the inputs after them that aren't.
    pub inputs: usize,
}

impl Capture {
    /// Takes the next block, with its samples (input by input) into buf. None when no block is
    /// waiting. The callback writes a block's samples before its header, so they're there.
    pub fn read(&mut self, buf: &mut Vec<f32>) -> Option<BlockHeader> {
        let h = self.headers.pop().ok()?;
        let k = h.frames as usize * self.inputs;
        buf.resize(k, 0.0);
        if let Ok(chunk) = self.samples.read_chunk(k) {
            let (a, b) = chunk.as_slices();
            buf[..a.len()].copy_from_slice(a);
            buf[a.len()..].copy_from_slice(b);
            chunk.commit_all();
        }
        Some(h)
    }

    /// How full the ring is, 0–1.
    pub fn fill(&self) -> f32 {
        if self.capacity == 0 { 0.0 } else { self.samples.slots() as f32 / self.capacity as f32 }
    }
}

/// The feeder's end of the playback ring.
pub struct Playback {
    headers: Producer<PlayHeader>,
    samples: Producer<f32>,
    tracks: usize,
}

impl Playback {
    /// Whether there's room for a block.
    pub fn space(&self) -> bool {
        self.headers.slots() >= 1 && self.samples.slots() >= PBLOCK * self.tracks
    }

    /// Queues a block: PBLOCK frames of each track in turn, at take position pos.
    pub fn write(&mut self, seek: u32, pos: i64, data: &[f32]) {
        if let Ok(chunk) = self.samples.write_chunk_uninit(PBLOCK * self.tracks) {
            chunk.fill_from_iter(data.iter().copied());
            let _ = self.headers.push(PlayHeader { seek, pos });
        }
    }
}
