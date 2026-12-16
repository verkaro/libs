//! SFZ instruments played one-shot, as a drum is: the regions a note picks (keys, velocity,
//! round robin, random), the hits sounding on `dsp-hit`, each with its envelope and level, and
//! the chokes inside an instrument. Written for belinda, 2026-12-16 (`RFC-sfz-reader.md`); the
//! list of hits, the cutting of the oldest and the stop at a frame came from belinda's mixer of
//! that day. No JACK: it adds into buffers it's given.
//!
//! - **A hit keeps nothing between blocks,** so any cutting up of the time gives the same bits.
//!   The envelope is worked from the frame.
//! - **Nothing allocates** once a [`Sampler`] is made, so it may run on JACK's thread.
//! - **One-shot only:** looped regions are refused at load, and `loop_mode=no_loop` plays to the
//!   end, there being no note-off.
//! - **The envelope's shape** is a stopgap till `RFC-sfz-reader.md`'s question 5 is answered:
//!   attack in a straight line, decay and release as sfz's ARIA has them, `exp(-8 t/T)`.
//! - **`group` and `off_by` act inside one instrument.** Cuts between instruments are the host's
//!   ([`Sampler::cut`]).

use std::sync::Arc;

use dsp_hit::{CUT, Hit, Trim, ramp};
use dsp_resample::read::{self, MOST, Weights};
use file_sfz::{OffMode, Region};

mod load;
#[cfg(test)]
mod tests;

pub use load::{Instrument, Loader, Sample, Zone};

/// Frames worked at a time.
const BLOCK: usize = 1024;
/// Room past the most hits, for those cut and still on their way out.
const SPARE: usize = 64;

/// How a note is struck.
#[derive(Clone, Copy, Debug)]
pub struct Play {
    pub key: u8,
    pub vel: u8,
    /// The host's tuning, on top of the region's.
    pub semitones: f64,
    /// The share of the sound let ring, to 1: it fades over the second half of that.
    pub ring: f64,
}

#[derive(Clone, Copy)]
struct Playing {
    instrument: usize,
    zone: usize,
    /// The frame it was struck at.
    place: i64,
    /// Which note struck it, so a note doesn't choke its own regions.
    note: u64,
    level: f64,
    /// Left and right, for two outputs.
    pan: [f64; 2],
    hit: Hit,
    /// From which frame of it the release runs, and over how many.
    release: Option<(i64, i64)>,
    /// Cut to make room: no longer counted.
    cut: bool,
}

pub struct Sampler {
    rate: u32,
    instruments: Vec<Arc<Instrument>>,
    most: usize,
    seed: u64,
    sounding: Vec<Playing>,
    /// Each region's round-robin count.
    counts: Vec<Vec<u32>>,
    /// Each instrument's notes so far.
    struck: Vec<u64>,
    notes: u64,
    now: i64,
    clamped: u64,
    weights: Box<Weights>,
    work: [Vec<f64>; 2],
}

/// The velocity's level: the usual curve is the square, and `amp_velcurve_N` draws another, in
/// straight lines from 0 at 0 to 1 at 127 where they're not said.
fn velocity(r: &Region, vel: u8) -> f64 {
    let v = f64::from(vel);
    let curve = if r.amp_velcurve.is_empty() {
        (v / 127.0) * (v / 127.0)
    } else {
        let (mut lo, mut hi) = ((0.0, 0.0), (127.0, 1.0));
        for &(at, level) in &r.amp_velcurve {
            if at <= vel {
                lo = (f64::from(at), level);
            }
            if at >= vel {
                hi = (f64::from(at), level);
                break;
            }
        }
        if hi.0 > lo.0 { lo.1 + (hi.1 - lo.1) * (v - lo.0) / (hi.0 - lo.0) } else { hi.1 }
    };
    let track = r.amp_veltrack / 100.0;
    if track >= 0.0 { 1.0 - track + track * curve } else { 1.0 + track * curve }
}

/// The envelope at frame `k` of a hit.
fn envelope(r: &Region, rate: u32, release: Option<(i64, i64)>, k: i64) -> f64 {
    let frames = |secs: f64| secs * f64::from(rate);
    let (a, h, d) = (frames(r.ampeg_attack), frames(r.ampeg_hold), frames(r.ampeg_decay));
    let s = r.ampeg_sustain / 100.0;
    let t = k as f64;
    let mut level = if t < a {
        t / a
    } else if t < a + h {
        1.0
    } else if d > 0.0 {
        s + (1.0 - s) * libm::exp(-8.0 * (t - a - h) / d)
    } else {
        s
    };
    if let Some((at, over)) = release
        && k >= at
    {
        level *= libm::exp(-8.0 * (k - at) as f64 / over.max(1) as f64);
    }
    level
}

impl Sampler {
    /// `most` hits sound at once; past that the oldest is cut. `seed` is for `lorand`. Allocates,
    /// and warms the resampler: off JACK's thread.
    pub fn new(rate: u32, instruments: Vec<Arc<Instrument>>, most: usize, seed: u64) -> Sampler {
        read::warm();
        let counts = instruments.iter().map(|i| vec![0; i.zones().len()]).collect();
        let struck = vec![0; instruments.len()];
        Sampler {
            rate,
            instruments,
            most: most.max(1),
            seed,
            sounding: Vec::with_capacity(most.max(1) + SPARE),
            counts,
            struck,
            notes: 0,
            now: 0,
            clamped: 0,
            weights: Box::new(Weights::new()),
            work: [vec![0.0; BLOCK], vec![0.0; BLOCK]],
        }
    }

    /// Frames gone by ([`Sampler::advance`]).
    pub fn now(&self) -> u64 {
        self.now as u64
    }

    pub fn sounding(&self) -> bool {
        !self.sounding.is_empty()
    }

    /// Hits asked to go further than two octaves, and held to it.
    pub fn clamped(&self) -> u64 {
        self.clamped
    }

    /// Silent, and the round robins and random picks from the start: a PLAY.
    pub fn reset(&mut self) {
        self.sounding.clear();
        self.counts.iter_mut().for_each(|c| c.fill(0));
        self.struck.fill(0);
    }

    fn stop(p: &mut Playing, r: &Region, mode: OffMode, now: i64, rate: u32) {
        let at = now - p.place;
        let fast = ramp(CUT, rate);
        match mode {
            OffMode::Fast => p.hit = p.hit.stopped(at, fast),
            OffMode::Time => p.hit = p.hit.stopped(at, ramp(r.off_time, rate)),
            OffMode::Normal => {
                let over = ramp(r.ampeg_release, rate);
                if p.release.is_none_or(|was| at < was.0) {
                    p.release = Some((at, over));
                }
                // By then it's some 70 dB down.
                p.hit = p.hit.stopped(at + over, fast);
            }
        }
    }

    /// Strikes a note at the frame that's been advanced to.
    pub fn hit(&mut self, instrument: usize, play: Play) {
        let Some(bank) = self.instruments.get(instrument).cloned() else { return };
        self.notes += 1;
        let draw = core_rng::draw(self.seed, instrument as u64, self.struck[instrument], 0);
        self.struck[instrument] += 1;
        let (now, rate) = (self.now, self.rate);
        for (z, zone) in bank.zones().iter().enumerate() {
            let r = &zone.region;
            if !(r.lokey..=r.hikey).contains(&play.key) || !(r.lovel..=r.hivel).contains(&play.vel) {
                continue;
            }
            // The count runs for every note the region's keys and velocities take.
            let turn = self.counts[instrument][z] % r.seq_length;
            self.counts[instrument][z] = (turn + 1) % r.seq_length;
            if turn + 1 != r.seq_position || draw < r.lorand || draw >= r.hirand {
                continue;
            }
            if r.group != 0 {
                for p in &mut self.sounding {
                    if p.instrument == instrument && p.note != self.notes {
                        let other = &bank.zones()[p.zone].region;
                        if other.off_by == Some(r.group) {
                            Sampler::stop(p, other, other.off_mode, now, rate);
                        }
                    }
                }
            }
            if r.end == Some(-1) {
                continue;
            }
            let len = zone.sample.channels[0].len();
            let end = r.end.map_or(len, |e| usize::try_from(e + 1).unwrap_or(len)).min(len);
            let begin = usize::try_from(r.offset).unwrap_or(len).min(end);
            // The beat where it begins, so an offset sound starts on its frame.
            let trim = Trim { begin, end, beat: begin };
            let keys = f64::from(i32::from(play.key) - i32::from(r.pitch_keycenter));
            let semitones = keys * f64::from(r.pitch_keytrack) / 100.0
                + f64::from(r.tune) / 100.0
                + f64::from(r.transpose)
                + play.semitones;
            let speed = read::speed(semitones) * f64::from(zone.sample.rate) / f64::from(rate);
            if !(MOST.recip()..=MOST).contains(&speed) {
                self.clamped += 1;
            }
            let mut hit = Hit::new(len, trim, speed, rate);
            if play.ring < 1.0 {
                let half = (hit.runs_out() as f64 * play.ring.max(0.0) / 2.0) as i64;
                hit = hit.stopped(half, half);
            }
            let level = libm::pow(10.0, r.volume / 20.0) * velocity(r, play.vel);
            let side = r.pan / 100.0;
            let pan = [(1.0 - side).min(1.0), (1.0 + side).min(1.0)];
            if self.sounding.iter().filter(|p| !p.cut).count() >= self.most
                && let Some(p) = self.sounding.iter_mut().find(|p| !p.cut)
            {
                p.hit = p.hit.stopped(now - p.place, ramp(CUT, rate));
                p.cut = true;
            }
            if self.sounding.len() == self.most + SPARE {
                // More than the room to fade in, all within a cut's length: the oldest goes dead.
                self.sounding.remove(0);
            }
            self.sounding.push(Playing {
                instrument,
                zone: z,
                place: now,
                note: self.notes,
                level,
                pan,
                hit,
                release: None,
                cut: false,
            });
        }
    }

    /// Cuts all that's sounding of an instrument, from here.
    pub fn cut(&mut self, instrument: usize) {
        let (now, over) = (self.now, ramp(CUT, self.rate));
        for p in self.sounding.iter_mut().filter(|p| p.instrument == instrument) {
            p.hit = p.hit.stopped(now - p.place, over);
        }
    }

    /// Adds an instrument's next `out[0].len()` frames to one output or two. To one, a stereo
    /// sample gives its left; to two, a mono one is placed by its region's pan.
    pub fn add<const C: usize>(&mut self, instrument: usize, mut out: [&mut [f64]; C]) {
        let n = out.iter().map(|o| o.len()).min().unwrap_or(0);
        let Some(bank) = self.instruments.get(instrument) else { return };
        for p in self.sounding.iter().filter(|p| p.instrument == instrument) {
            let zone = &bank.zones()[p.zone];
            let sound: [&[f32]; 2] = {
                let c = &zone.sample.channels;
                [&c[0], &c[c.len() - 1]]
            };
            let mut done = 0;
            while done < n {
                let m = (n - done).min(BLOCK);
                let from = self.now + done as i64 - p.place;
                let [l, r] = &mut self.work;
                l[..m].fill(0.0);
                r[..m].fill(0.0);
                if C == 1 {
                    p.hit.add([sound[0]], &mut self.weights, from, 1.0, [&mut l[..m]]);
                } else {
                    p.hit.add(sound, &mut self.weights, from, 1.0, [&mut l[..m], &mut r[..m]]);
                }
                for k in 0..m {
                    let at = from + k as i64;
                    if at < p.hit.first() || at >= p.hit.end() {
                        continue;
                    }
                    let g = p.level * envelope(&zone.region, self.rate, p.release, at);
                    for (c, o) in out.iter_mut().enumerate() {
                        let side = if C == 1 { 1.0 } else { p.pan[c.min(1)] };
                        o[done + k] += self.work[c.min(1)][k] * g * side;
                    }
                }
                done += m;
            }
        }
    }

    /// The frames that have been added are gone by.
    pub fn advance(&mut self, frames: usize) {
        self.now += frames as i64;
        let now = self.now;
        self.sounding.retain(|p| now - p.place < p.hit.end());
    }
}
