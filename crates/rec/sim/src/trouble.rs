//! The trouble a real deck runs into, now and then, for a demo (Dexter's hidden one):
//! an input driven too hot, an xrun, playback falling behind the disk (only while something
//! plays from tape), and a recording losing frames when the disk can't keep up (only while
//! recording, after the buffer has visibly filled). Each happens as it would for real, with the
//! same log lines as the JACK engine's.

use std::sync::Arc;

use rec_log::Log;
use rec_protocol::Health;

/// A small, seeded random source: the same demo each time for the same seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64*
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

pub(crate) struct Trouble {
    rng: Rng,
    /// The chance of trouble in a block.
    chance: f64,
    blocks_per_second: f64,
    log: Arc<Log>,
    pub(crate) health: Health,
    /// An input driven hot: its track, and blocks to go.
    hot: Option<(usize, u32)>,
    /// The buffer filling toward a drop: blocks gone, blocks it takes.
    filling: Option<(u32, u32)>,
}

/// What a block is doing, as far as trouble goes.
pub(crate) struct Block {
    pub pos: i64,
    pub rate: f64,
    pub tracks: usize,
    pub playing: bool,
    pub recording: bool,
}

/// What a block's trouble does to it.
#[derive(Default)]
pub(crate) struct Effects {
    /// This track's input is driven to just under full scale.
    pub hot: Option<usize>,
    /// Playback had nothing to play in this block.
    pub underrun: bool,
}

impl Trouble {
    /// Trouble every `every` seconds on average.
    pub(crate) fn new(every: f64, blocks_per_second: f64, seed: u64, log: Arc<Log>) -> Trouble {
        Trouble {
            rng: Rng(seed ^ 0x9E37_79B9_7F4A_7C15 | 1),
            chance: 1.0 / (every * blocks_per_second).max(1.0),
            blocks_per_second,
            log,
            health: Health { dsp_load: 12.0, ..Health::default() },
            hot: None,
            filling: None,
        }
    }

    pub(crate) fn block(&mut self, b: &Block) -> Effects {
        let mut fx = Effects::default();
        // DSP load wanders a little.
        let d = self.health.dsp_load as f64 + (self.rng.unit() - 0.5) * 0.8;
        self.health.dsp_load = d.clamp(6.0, 28.0) as f32;

        if self.rng.unit() < self.chance {
            // The kinds that can happen now, weighted.
            let mut kinds = vec![(Kind::Hot, 3), (Kind::Xrun, 1)];
            if b.playing {
                kinds.push((Kind::Underrun, 3));
            }
            if b.recording && self.filling.is_none() {
                kinds.push((Kind::Filling, 3));
            }
            let total: u64 = kinds.iter().map(|k| k.1).sum();
            let mut pick = self.rng.next() % total;
            let mut kind = kinds[0].0;
            for &(k, weight) in &kinds {
                if pick < weight {
                    kind = k;
                    break;
                }
                pick -= weight;
            }
            match kind {
                Kind::Hot => {
                    let track = (self.rng.next() % b.tracks.max(1) as u64) as usize;
                    self.hot = Some((track, (0.3 * self.blocks_per_second) as u32 + 1));
                }
                Kind::Xrun => self.health.xruns += 1,
                Kind::Underrun => {
                    let n = 1 + self.rng.next() % 3;
                    self.health.underruns += n as i64;
                    fx.underrun = true;
                    self.log.warn(format!(
                        "playback fell behind at {} ({n} periods): the disk was slow; the recording isn't affected",
                        clock(b.pos, b.rate)
                    ));
                }
                Kind::Filling => self.filling = Some((0, (2.0 * self.blocks_per_second) as u32 + 1)),
            }
        }

        if let Some((track, left)) = self.hot {
            fx.hot = Some(track);
            self.hot = if left > 1 { Some((track, left - 1)) } else { None };
        }
        // The buffer between audio and disk: it fills when the disk falls behind, and a
        // recording loses frames when it's full; otherwise it stays near empty.
        match self.filling {
            Some((gone, takes)) if b.recording => {
                self.health.buffer_fill = 0.97 * (gone + 1) as f32 / takes as f32;
                if gone + 1 >= takes {
                    let lost = (b.rate * 0.05) as i64;
                    self.health.dropped += lost;
                    self.log.warn(format!("{lost} frames lost (the disk fell behind), filled with silence"));
                    self.filling = None;
                    self.health.buffer_fill = 0.0;
                } else {
                    self.filling = Some((gone + 1, takes));
                }
            }
            Some(_) => self.filling = None, // not recording: the disk catches up
            None => self.health.buffer_fill = (self.health.buffer_fill * 0.9).max(0.0),
        }
        fx
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Hot,
    Xrun,
    Underrun,
    Filling,
}

/// A position as `h:mm:ss.t`, as the engine's log has it.
fn clock(pos: i64, rate: f64) -> String {
    let t = (pos.max(0) as f64 / rate * 10.0) as i64; // tenths
    format!("{}:{:02}:{:02}.{}", t / 36_000, t / 600 % 60, t / 10 % 60, t % 10)
}
