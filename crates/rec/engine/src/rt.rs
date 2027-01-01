//! What runs on JACK's thread, each period:
//!
//! - **Playback.** It plays blocks the feeder reads from the take into a ring, to the monitor
//!   mixes (`docs/monitor.md`: each a stereo tape return, with every track's gains in it) and
//!   each track's own output (its direct out, at full level), for the tracks in the play mask
//!   and not muted. Gains ramp over a period, or the time it's given ([`Rt::with_fade`]), so muting, a fader, seeking and stopping don't
//!   click; SOLO silences the tracks not soloed in the control room's mix, and MONO gives each
//!   track the mean of its two gains on both sides of it, so it plays (L+R)/2. The mixes then get
//!   their level (MIX LEVEL, ramped too), and going past full scale latches MIX CLIP; each
//!   mix's peak is kept for its meter (`docs/screen.md`). It keeps the take's time: on a seek it cues
//!   (silence) until the seek's first block is there, then rolls from the position, advancing
//!   every period whatever happens.
//! - **The sound of a wind.** While the deck winds, a whir from the tape's speed (the suite's `synth-spool`)
//!   goes into the control room's mix, where the user has turned it on.
//! - **Capture.** It copies every input into a ring as one block, stamped with the take position
//!   it played in the same period (`q`), so what's recorded and what's played share a timeline.
//!
//! Nothing here allocates, locks, blocks or makes a syscall: it's atomics and ring chunks, over
//! buffers sized before the client is activated.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, AtomicU64, Ordering};

/// Hundredths of a dB as a gain.
fn gain_of(centi_db: i32) -> f32 {
    if centi_db == MIX_OUT_OFF {
        return 0.0;
    }
    10f32.powf(centi_db as f32 / 2000.0)
}

/// A mix's output level for off, in [`Control::mix_out_centi`].
pub const MIX_OUT_OFF: i32 = i32::MIN;

use rtrb::{Consumer, Producer};
use synth_spool::{Settings as SpoolSettings, Spool};

/// The most inputs one client records (and the tracks the play mask can hold).
pub const MAX_IN: usize = 64;
/// The frames in each block of the playback ring.
pub const PBLOCK: usize = 1024;
/// The most monitor mixes.
pub const MAX_MIXES: usize = 8;

/// Each track's gains in each mix, left and right, as an f32's bits: the rest of the engine sets
/// them at any time, and the callback ramps to them.
pub struct MixGains(Box<[AtomicU32]>);

impl Default for MixGains {
    fn default() -> MixGains {
        MixGains((0..MAX_MIXES * MAX_IN * 2).map(|_| AtomicU32::new(0)).collect())
    }
}

impl MixGains {
    fn at(mix: usize, track: usize) -> usize {
        (mix * MAX_IN + track) * 2
    }

    pub fn set(&self, mix: usize, track: usize, left: f32, right: f32) {
        if mix < MAX_MIXES && track < MAX_IN {
            let i = MixGains::at(mix, track);
            self.0[i].store(left.to_bits(), Ordering::Relaxed);
            self.0[i + 1].store(right.to_bits(), Ordering::Relaxed);
        }
    }

    /// Track's gain in mix, on the left (side 0) or the right (1).
    pub fn get(&self, mix: usize, track: usize, side: usize) -> f32 {
        f32::from_bits(self.0[MixGains::at(mix, track) + side].load(Ordering::Relaxed))
    }
}

/// One period of every input, as the capture ring carries it; its samples follow in the sample
/// ring, input by input.
#[derive(Clone, Copy, Debug)]
pub struct BlockHeader {
    /// Samples per input.
    pub frames: u32,
    /// Frames lost to a full ring just before this block.
    pub dropped: u32,
    /// JACK's frame time at the start of the period.
    pub frame_time: u32,
    /// The take position played in this period, if it rolled.
    pub q: i64,
    /// The seek q belongs to.
    pub seek: u32,
    /// This period played positions q to q+frames.
    pub rolling: bool,
    /// Each track's peak in what was played this period.
    pub play_peak: [f32; MAX_IN],
}

/// A block of the playback ring; its PBLOCK samples of each track follow in the sample ring.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlayHeader {
    /// The seek it belongs to.
    pub seek: u32,
    /// The take position of its first frame.
    pub pos: i64,
}

/// How long the whir goes on at a speed nobody has said again: an engine that has stuck isn't winding.
const WIND_STALE_S: f64 = 0.5;

/// An `AtomicI32` that starts off.
pub struct WindLevel(pub AtomicI32);

impl Default for WindLevel {
    fn default() -> WindLevel {
        WindLevel(AtomicI32::new(MIX_OUT_OFF))
    }
}

/// What the rest of the engine and the callback share: the seek asked for, and counts.
#[derive(Default)]
pub struct Control {
    /// The seek being asked for. Set last, after cue_pos and play_on.
    pub req_gen: AtomicU32,
    /// Roll from cue_pos (true), or stop.
    pub play_on: AtomicBool,
    pub cue_pos: AtomicI64,
    /// The tracks to hear: bit i is track i+1.
    pub play_mask: AtomicU64,
    /// The tracks muted: heard nowhere, though still played (their meters show the tape).
    pub mute_mask: AtomicU64,
    /// The tracks played with their polarity flipped: their gain is −1, not +1, so the ramp to
    /// it goes through zero and a flip doesn't click.
    pub flip_mask: AtomicU64,
    /// Each track's gains in each mix.
    pub mix_gains: MixGains,
    /// SOLO: the tracks the control room's mix hears alone (none: all).
    pub solo_mask: AtomicU64,
    /// MONO: the control room's mix summed to mono.
    pub mono: AtomicBool,
    /// The monitor mix's level, in hundredths of a dB (0: as mixed).
    pub mix_centi_db: AtomicI32,
    /// Each mix's output level (`docs/monitor-page.md`), in hundredths of a dB after MIX LEVEL
    /// (0: as mixed, [`MIX_OUT_OFF`]: off).
    pub mix_out_centi: [AtomicI32; MAX_MIXES],
    /// The monitor mix went past full scale: latched until cleared.
    pub mix_clip: AtomicBool,
    /// Each mix's peak since it was last taken ([`Control::take_mix_peak`]): what goes out,
    /// after its level, as an `f32`'s bits (for a value of 0 or more, they order as it does).
    pub mix_peak: [AtomicU32; MAX_MIXES],
    /// The whir as the tape winds: its level, in hundredths of a dBFS ([`MIX_OUT_OFF`], as it starts: off).
    pub wind_level: WindLevel,
    /// How fast the tape winds ([`Control::wind`]).
    wind: AtomicU64,
    /// Periods after a seek in which an empty playback ring is expected.
    pub grace: AtomicI32,
    pub underruns: AtomicI64,
    /// Frames the capture ring had no room for.
    pub dropped: AtomicI64,
    pub xruns: AtomicI64,
    /// The server has gone away.
    pub shut_down: AtomicBool,
}

impl Control {
    /// Mix m's peak since the last time, linear; 0 again from now.
    pub fn take_mix_peak(&self, m: usize) -> f32 {
        self.mix_peak.get(m).map_or(0.0, |p| f32::from_bits(p.swap(0, Ordering::Relaxed)))
    }

    /// The tape winds at speed, times play speed (under 0 on REW; 0, it doesn't). Said again at every block,
    /// with a count beside it: if it isn't, the whir stops ([`WIND_STALE_S`]).
    pub fn wind(&self, speed: f32) {
        let n = (self.wind.load(Ordering::Relaxed) >> 32) as u32;
        self.wind.store((n.wrapping_add(1) as u64) << 32 | speed.to_bits() as u64, Ordering::Relaxed);
    }

    /// Starts seek id: the callback fades out, drops everything queued before id, and cues
    /// pos (or with on false, stops).
    pub fn seek(&self, id: u32, on: bool, pos: i64) {
        self.grace.store(32, Ordering::Release);
        self.cue_pos.store(pos, Ordering::Release);
        self.play_on.store(on, Ordering::Release);
        self.req_gen.store(id, Ordering::Release);
    }
}

/// Where a track plays: to its own output, and into the mixes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Route {
    /// The index of its direct out (after the mixes' pairs): every track has one.
    pub direct: usize,
    /// Its gains in the first mix to start with (0 and 0: out of it), which [`Control::mix_gains`]
    /// changes from then on.
    pub left: f32,
    pub right: f32,
}

/// The ring ends the callback owns.
pub struct RtRings {
    pub cap_headers: Producer<BlockHeader>,
    pub cap_samples: Producer<f32>,
    pub play_headers: Consumer<PlayHeader>,
    pub play_samples: Consumer<f32>,
}

/// A gain on its way to another in a straight line, and there exactly. It's worked out from where the
/// line began, so it's the same however the line is cut into periods.
#[derive(Clone, Copy, Debug, Default)]
struct Ramp {
    from: f32,
    to: f32,
    step: f32,
    done: usize,
    over: usize,
}

impl Ramp {
    /// At v, and staying there.
    fn at(v: f32) -> Ramp {
        Ramp { from: v, to: v, ..Ramp::default() }
    }

    /// Sets off for `to` from where it is, to be there in so many frames. Going there already, it goes on.
    fn aim(&mut self, to: f32, over: usize) {
        if to != self.to {
            let (from, step, t) = self.line();
            let from = from + step * t as f32;
            *self = Ramp { from, to, step: (to - from) / over as f32, done: 0, over };
        }
    }

    /// The frames until it's there: 0, it is.
    fn left(&self) -> usize {
        self.over - self.done
    }

    /// The gain k frames on is `from + step * (t + k)`, for as many as are [`left`](Ramp::left); there, for good.
    fn line(&self) -> (f32, f32, usize) {
        if self.left() > 0 { (self.from, self.step, self.done) } else { (self.to, 0.0, 0) }
    }

    fn pass(&mut self, frames: usize) {
        self.done = (self.done + frames).min(self.over);
    }
}

/// The callback's state.
pub struct Rt {
    n_in: usize,
    /// What's captured: the tracks, and any inputs after them that aren't.
    n_cap: usize,
    /// The mixes, each a pair of outputs from the first; the control room's, which SOLO is in.
    n_mix: usize,
    control: usize,
    /// How long a gain takes to change, in frames. None: the period it changes in.
    fade: Option<usize>,
    /// Each track's gains in each mix, left and right (`(mix * n_in + track) * 2`), and what they were
    /// as the period began.
    mg: Vec<Ramp>,
    mg0: Vec<Ramp>,
    ctrl: Arc<Control>,
    rings: RtRings,
    routes: Vec<Route>,
    dropped_pending: u32,

    // Playback.
    pbuf: Vec<f32>,
    pcur: PlayHeader,
    have_cur: bool,
    /// The seek being played.
    want_gen: u32,
    /// 0 stopped, 1 cueing (waiting for the first block), 2 rolling.
    roll: u8,
    /// The take position of the next frame to play.
    play_pos: i64,
    /// The frames left of the fade before a seek or a stop (0: there's none).
    leaving: usize,
    /// Each track's fade, 0–1, and what it was as the period began.
    gain: Vec<Ramp>,
    gain0: Vec<Ramp>,
    peaks: [f32; MAX_IN],
    // What this period played, for the capture block's header.
    hdr_rolling: bool,
    hdr_gen: u32,
    hdr_q: i64,
    /// Each mix's gain now (MIX LEVEL and its output level), and the level it was worked out
    /// from.
    mix_g: [Ramp; MAX_MIXES],
    mix_centi: [i32; MAX_MIXES],
    /// The whir, the level it was last set to, and what was last said of the wind and how many frames ago.
    spool: Spool,
    spool_centi: i32,
    said: u64,
    said_for: usize,
    stale: usize,
}

impl Rt {
    pub fn new(
        n_in: usize,
        n_mix: usize,
        control: usize,
        ctrl: Arc<Control>,
        rings: RtRings,
        routes: Vec<Route>,
        rate: u32,
    ) -> Rt {
        assert!(n_in <= MAX_IN && routes.len() == n_in && (1..=MAX_MIXES).contains(&n_mix));
        let mut mg = vec![Ramp::default(); n_mix * n_in * 2];
        for (c, r) in routes.iter().enumerate() {
            ctrl.mix_gains.set(0, c, r.left, r.right);
            (mg[c * 2], mg[c * 2 + 1]) = (Ramp::at(r.left), Ramp::at(r.right));
        }
        Rt {
            n_in,
            n_cap: n_in,
            n_mix,
            control: control.min(n_mix - 1),
            fade: None,
            mg0: mg.clone(),
            mg,
            ctrl,
            rings,
            routes,
            dropped_pending: 0,
            pbuf: vec![0.0; n_in * PBLOCK],
            pcur: PlayHeader::default(),
            have_cur: false,
            want_gen: 0,
            roll: 0,
            play_pos: 0,
            leaving: 0,
            gain: vec![Ramp::default(); n_in],
            gain0: vec![Ramp::default(); n_in],
            peaks: [0.0; MAX_IN],
            hdr_rolling: false,
            hdr_gen: 0,
            hdr_q: 0,
            mix_g: [Ramp::at(1.0); MAX_MIXES],
            mix_centi: [0; MAX_MIXES],
            spool: Spool::new(rate as f64, 1, &SpoolSettings::default()),
            spool_centi: MIX_OUT_OFF,
            said: 0,
            said_for: 0,
            stale: (WIND_STALE_S * rate as f64) as usize,
        }
    }

    /// Captures so many inputs that aren't tracks too, after the tracks': as many as the rings were
    /// made for ([`crate::Sizes::extra`]).
    pub fn with_extra(mut self, extra: usize) -> Rt {
        self.n_cap = self.n_in + extra;
        self
    }

    /// Every change of gain takes so many frames, whatever the period: a mute, a punch, a fader, a start, and the
    /// fade before a stop or a seek, which then waits for it. Left unsaid, each takes the period it comes in,
    /// which clicks at the shortest ones.
    pub fn with_fade(mut self, frames: usize) -> Rt {
        self.fade = Some(frames.max(1));
        self
    }

    /// One period of n frames: ins are the inputs (one per track), outs the outputs (each mix's
    /// left and right, then the direct outs). For tests: the process callback plays, then fetches the
    /// input buffers, then captures (see [`Rt::capture`]).
    pub fn period(&mut self, n: usize, ins: &[&[f32]], outs: &mut [&mut [f32]], frame_time: u32) {
        self.play(n, outs);
        self.capture(n, ins, frame_time);
    }

    /// Copies the inputs (the tracks', then any that aren't) into the capture ring, stamped with what this period played. The
    /// callback must fetch the input buffers after [`Rt::play`] has written the outputs: JACK hands an input connected to one of our own outputs over when it's
    /// fetched, so fetching it first would capture the previous period's output.
    pub fn capture(&mut self, n: usize, ins: &[&[f32]], frame_time: u32) {
        let r = &mut self.rings;
        if r.cap_samples.slots() >= n * self.n_cap && r.cap_headers.slots() >= 1 {
            // The samples first: a header always has its samples behind it.
            for input in &ins[..self.n_cap] {
                if let Ok(chunk) = r.cap_samples.write_chunk_uninit(n) {
                    chunk.fill_from_iter(input[..n].iter().copied());
                }
            }
            let h = BlockHeader {
                frames: n as u32,
                dropped: self.dropped_pending,
                frame_time,
                q: self.hdr_q,
                seek: self.hdr_gen,
                rolling: self.hdr_rolling,
                play_peak: self.peaks,
            };
            let _ = r.cap_headers.push(h);
            self.dropped_pending = 0;
        } else {
            // The disk can't keep up. The drain fills the gap with silence, so the tracks stay
            // in time with each other and with the counter.
            self.dropped_pending += n as u32;
            self.ctrl.dropped.fetch_add(n as i64, Ordering::Relaxed);
        }
    }

    /// Plays this period into the outputs, keeping the take's time, then sets the monitor
    /// mix's level.
    pub fn play(&mut self, n: usize, outs: &mut [&mut [f32]]) {
        self.play_tracks(n, outs);
        self.whir(n, outs);
        self.monitor(n, outs);
    }

    /// The sound of a wind (`docs/screen.md`), into the control room's mix alone, before its level: from
    /// the tape's speed, and none of what's on it. Playing or cueing cuts it, and so does turning it off.
    fn whir(&mut self, n: usize, outs: &mut [&mut [f32]]) {
        let said = self.ctrl.wind.load(Ordering::Relaxed);
        self.said_for = if said == self.said { self.said_for.saturating_add(n) } else { 0 };
        self.said = said;
        let centi = self.ctrl.wind_level.0.load(Ordering::Relaxed);
        if centi == MIX_OUT_OFF || self.roll != 0 {
            self.spool.cut();
        } else {
            if centi != self.spool_centi {
                self.spool
                    .settings(&SpoolSettings { level: centi as f64 / 100.0, ..SpoolSettings::default() });
                self.spool_centi = centi;
            }
            let speed = if self.said_for > self.stale { 0.0 } else { f32::from_bits(said as u32) as f64 };
            self.spool.set(speed);
        }
        if self.spool.is_silent() {
            return;
        }
        let Some([l, r]) = outs.chunks_mut(2).nth(self.control) else { return };
        for (l, r) in l[..n].iter_mut().zip(&mut r[..n]) {
            let v = self.spool.next() as f32;
            *l += v;
            *r += v;
        }
    }

    /// The mixes (the first outputs, a pair each) at MIX LEVEL and each its output level,
    /// ramped from what they were so a change doesn't click; past full scale latches MIX
    /// CLIP, and each mix's peak is kept for its meter. The direct outs are left as they are.
    fn monitor(&mut self, n: usize, outs: &mut [&mut [f32]]) {
        let level = self.ctrl.mix_centi_db.load(Ordering::Relaxed);
        let mut over = false;
        for (m, pair) in outs.chunks_mut(2).take(self.n_mix).enumerate() {
            let out = self.ctrl.mix_out_centi[m].load(Ordering::Relaxed);
            let centi = if out == MIX_OUT_OFF { MIX_OUT_OFF } else { level.saturating_add(out) };
            let ramp = &mut self.mix_g[m];
            if centi != self.mix_centi[m] {
                ramp.aim(gain_of(centi), self.fade.unwrap_or(n));
                self.mix_centi[m] = centi;
            }
            let mut peak = 0f32;
            let mut i = 0;
            while i < n {
                let run = if ramp.left() > 0 { ramp.left().min(n - i) } else { n - i };
                let (g, step, t) = ramp.line();
                for o in pair.iter_mut() {
                    for (k, v) in o[i..i + run].iter_mut().enumerate() {
                        *v *= g + step * (t + k) as f32;
                        peak = peak.max(v.abs());
                    }
                }
                ramp.pass(run);
                i += run;
            }
            over |= peak > 1.0;
            if peak > 0.0 && peak.is_finite() {
                self.ctrl.mix_peak[m].fetch_max(peak.to_bits(), Ordering::Relaxed);
            }
        }
        if over {
            self.ctrl.mix_clip.store(true, Ordering::Relaxed);
        }
    }

    fn play_tracks(&mut self, n: usize, outs: &mut [&mut [f32]]) {
        for o in outs.iter_mut() {
            o[..n].fill(0.0);
        }
        self.peaks = [0.0; MAX_IN];
        self.hdr_rolling = false;
        let req = self.ctrl.req_gen.load(Ordering::Acquire);
        let mask = self.ctrl.play_mask.load(Ordering::Relaxed) & !self.ctrl.mute_mask.load(Ordering::Relaxed);
        if self.ctrl.grace.load(Ordering::Acquire) > 0 {
            self.ctrl.grace.fetch_sub(1, Ordering::Release);
        }
        if req != self.want_gen {
            // A seek or a stop. What's playing fades out, over this period or as many as it takes;
            // then the new position is cued: the latest asked for, if there have been more.
            if self.roll == 2 {
                if self.leaving == 0 {
                    self.leaving = self.fade.unwrap_or(n);
                }
                (self.hdr_rolling, self.hdr_gen, self.hdr_q) = (true, self.want_gen, self.play_pos);
                self.play_period(outs, n, mask, true, req);
                self.leaving = self.leaving.saturating_sub(n);
                if self.leaving > 0 {
                    return;
                }
            }
            self.want_gen = req;
            self.have_cur = false;
            self.roll = if self.ctrl.play_on.load(Ordering::Acquire) { 1 } else { 0 };
            self.play_pos = self.ctrl.cue_pos.load(Ordering::Acquire);
            self.gain.fill(Ramp::default());
            return;
        }
        if self.roll == 1 {
            if !self.cue_ready() {
                return; // still cueing: the position waits
            }
            self.roll = 2;
        }
        if self.roll == 2 {
            (self.hdr_rolling, self.hdr_gen, self.hdr_q) = (true, self.want_gen, self.play_pos);
            self.play_period(outs, n, mask, false, req);
        }
    }

    /// Drops the block at the ring's head.
    fn skip_block(&mut self) {
        let _ = self.rings.play_headers.pop();
        let k = self.n_in * PBLOCK;
        if let Ok(chunk) = self.rings.play_samples.read_chunk(k) {
            chunk.commit_all();
        }
    }

    /// Loads the next block of the seek being played. False means none is ready. While fading
    /// out for a seek, it stops at the new seek's first block.
    fn next_block(&mut self, req: u32) -> bool {
        for _ in 0..256 {
            let Ok(h) = self.rings.play_headers.peek().copied() else { return false };
            if h.seek != self.want_gen {
                if h.seek == req {
                    return false; // keep it for after the fade
                }
                self.skip_block();
                continue;
            }
            let _ = self.rings.play_headers.pop();
            let k = self.n_in * PBLOCK;
            match self.rings.play_samples.read_chunk(k) {
                Ok(chunk) => {
                    let (a, b) = chunk.as_slices();
                    self.pbuf[..a.len()].copy_from_slice(a);
                    self.pbuf[a.len()..a.len() + b.len()].copy_from_slice(b);
                    chunk.commit_all();
                }
                Err(_) => return false, // can't happen: the samples go in before the header
            }
            self.pcur = h;
            return true;
        }
        false
    }

    /// Whether the first block of the seek being cued is in the ring, dropping older seeks'
    /// blocks ahead of it.
    fn cue_ready(&mut self) -> bool {
        for _ in 0..256 {
            let Ok(h) = self.rings.play_headers.peek().copied() else { return false };
            if h.seek == self.want_gen {
                return true;
            }
            self.skip_block();
        }
        false
    }

    /// Plays take positions play_pos to play_pos+n, and advances play_pos by n whatever happens:
    /// the position is a clock. Each frame comes from the block holding its position; a missing
    /// one is silence. With fade_out, every track fades to 0 (a seek or a stop).
    fn play_period(&mut self, outs: &mut [&mut [f32]], n: usize, mask: u64, fade_out: bool, req: u32) {
        let over = self.fade.unwrap_or(n);
        self.gain0.copy_from_slice(&self.gain);
        self.mg0.copy_from_slice(&self.mg);
        let flip = self.ctrl.flip_mask.load(Ordering::Relaxed);
        for c in 0..self.n_in {
            let side = if (flip >> c) & 1 == 1 { -1.0 } else { 1.0 };
            let target = if !fade_out && (mask >> c) & 1 == 1 { side } else { 0.0 };
            self.gain[c].aim(target, over);
        }
        // The mixes' gains, ramped to where they're set; SOLO and MONO in the control room's.
        let solo = self.ctrl.solo_mask.load(Ordering::Relaxed);
        let mono = self.ctrl.mono.load(Ordering::Relaxed);
        for m in 0..self.n_mix {
            for c in 0..self.n_in {
                let soloed_out = solo != 0 && m == self.control && (solo >> c) & 1 == 0;
                let g = &self.ctrl.mix_gains;
                let both = (mono && m == self.control).then(|| (g.get(m, c, 0) + g.get(m, c, 1)) / 2.0);
                for side in 0..2 {
                    let i = (m * self.n_in + c) * 2 + side;
                    let target = if soloed_out { 0.0 } else { both.unwrap_or_else(|| g.get(m, c, side)) };
                    self.mg[i].aim(target, over);
                }
            }
        }
        let mut played = false;
        let mut i = 0;
        while i < n {
            let p = self.play_pos + i as i64;
            if !self.have_cur || self.pcur.pos + PBLOCK as i64 <= p {
                self.have_cur = self.next_block(req);
                if !self.have_cur {
                    if !fade_out && self.ctrl.grace.load(Ordering::Acquire) == 0 {
                        self.ctrl.underruns.fetch_add(1, Ordering::Relaxed);
                    }
                    break;
                }
                continue;
            }
            if self.pcur.pos > p {
                // Nothing queued for these positions.
                let gap = ((self.pcur.pos - p) as usize).min(n - i);
                self.pass(gap);
                i += gap;
                continue;
            }
            let off = (p - self.pcur.pos) as usize;
            // No further than the first ramp to end, so each is one straight line in it.
            let ends = self.gain.iter().chain(&self.mg).map(Ramp::left).filter(|&l| l > 0).min();
            let run = (n - i).min(PBLOCK - off).min(ends.unwrap_or(n));
            for c in 0..self.n_in {
                let x = &self.pbuf[c * PBLOCK + off..c * PBLOCK + off + run];
                self.peaks[c] = x.iter().fold(self.peaks[c], |pk, v| pk.max(v.abs()));
                let (g, step, at) = self.gain[c].line();
                if g == 0.0 && step == 0.0 {
                    continue; // not heard
                }
                let faded = |k: usize| (g + step * (at + k) as f32) * x[k];
                for (k, o) in outs[self.routes[c].direct][i..i + run].iter_mut().enumerate() {
                    *o += faded(k);
                }
                for m in 0..self.n_mix {
                    for side in 0..2 {
                        let (g, step, at) = self.mg[(m * self.n_in + c) * 2 + side].line();
                        for (k, o) in outs[2 * m + side][i..i + run].iter_mut().enumerate() {
                            *o += faded(k) * (g + step * (at + k) as f32);
                        }
                    }
                }
            }
            self.pass(run);
            played = true;
            i += run;
        }
        self.pass(n - i);
        if !played {
            // Nothing to play: keep the fades where they were, so they happen on real audio. But not
            // the one before a seek, which ends in its time.
            if !fade_out {
                self.gain.copy_from_slice(&self.gain0);
            }
            self.mg.copy_from_slice(&self.mg0);
        }
        self.play_pos += n as i64;
    }

    /// So many frames of every track's ramps have gone by.
    fn pass(&mut self, frames: usize) {
        self.gain.iter_mut().chain(&mut self.mg).for_each(|r| r.pass(frames));
    }
}

#[cfg(test)]
mod tests;
