//! The `Drive` unit: see the crate's header.

use crate::curve;
use core_units::{db_to_gain, gain_to_db_floored};
use dsp_biquad::First;
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Kind, MEMORY_DB, Mark, Memory, RAMP_S, Ramp, Scale, Shows,
    TAIL_DB, Unit, Wake, ring, samples,
};
use dsp_resample::twice::{Down, Up};

#[cfg(test)]
mod specs;
#[cfg(test)]
mod tests;

/// How late the sound comes out, whole samples, at any rate: the round trip to 8× and back, and
/// the sixteenth of a sample the averaging adds. Right at the bottom; later above a few kHz, since
/// the half-bands' phase isn't linear.
pub const LATENCY: usize = 7;

/// How long the round trip rings after a sound at half the rate, its slowest, stops: samples past
/// [`LATENCY`], at any rate, to 60 dB down (237 measured 2026-12-23) and to 150 (485).
const RING: usize = 240;
const REACH: usize = 500;

/// How far up the curve is worked: three doublings. At 4× a soft curve driven 24 dB leaves −78 dBFS
/// of folding under a 9 kHz tone; at 8×, −117 (Warren, 2026-12-19; the brief's section 5).
const OVER: usize = 8;

/// The lopsided curve's DC blocker, Hz.
const HIGHPASS: f64 = 2.0;

/// A filter state below this is set to exactly 0.
const FLUSH: f64 = 1e-200;

const ON: &[&str] = &["out", "in"];
const VOICINGS: &[&str] = &["soft", "lopsided", "hard", "fold"];

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "ON",
        long: "Drive in, or out and the sound left as it was",
        kind: Kind::Switch { positions: ON, ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "voicing",
        short: "VOICE",
        long: "How it bends what's too loud: soft rounds it over, warm; lopsided bends one side more than the \
               other, fuller, like a valve; hard cuts it off flat, harsh and buzzing; fold turns it back on \
               itself, bright and metallic, and stranger the harder it's driven",
        kind: Kind::Switch { positions: VOICINGS, ratios: false },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "drive",
        short: "DRIVE",
        long: "How hard the sound is pushed into the curve: at 0 dB only its loudest moments bend; more makes it \
               thicker and dirtier, and evens out loud and quiet",
        kind: Kind::Value { lo: 0.0, hi: 30.0, scale: Scale::Linear, fine: 0.5, coarse: 3.0, unit: Unit::Db },
        default: 12.0,
        detent: 12.0,
    },
    Control {
        id: "bias",
        short: "BIAS",
        long: "How uneven the two sides are, in lopsided only: at 0 it's much the same as soft; more is fuller and \
               rougher",
        kind: Kind::Value {
            lo: 0.0,
            hi: 0.5,
            scale: Scale::Linear,
            fine: 0.01,
            coarse: 0.05,
            unit: Unit::Plain,
        },
        default: 0.3,
        detent: 0.3,
    },
    Control {
        id: "output",
        short: "OUT",
        long: "How loud it comes out, clean and driven together: the drive takes the peaks down, so turn it up \
               to have the level back",
        kind: Kind::Value {
            lo: -24.0,
            hi: 24.0,
            scale: Scale::Linear,
            fine: 0.5,
            coarse: 3.0,
            unit: Unit::Db,
        },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "mix",
        short: "MIX",
        long: "How much of what's heard is driven: 100 % is all of it, 0 % is the sound as it came in; between, \
               the clean sound keeps its shape under the dirt",
        kind: Kind::Value {
            lo: 0.0,
            hi: 100.0,
            scale: Scale::Linear,
            fine: 1.0,
            coarse: 10.0,
            unit: Unit::itself(Shows::Percent),
        },
        default: 100.0,
        detent: 100.0,
    },
];

/// Drive's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// Which curve.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Voicing {
    #[default]
    Soft,
    Lopsided,
    Hard,
    Fold,
}

impl Voicing {
    pub const ALL: [Voicing; 4] = [Voicing::Soft, Voicing::Lopsided, Voicing::Hard, Voicing::Fold];
}

/// Drive's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub voicing: Voicing,
    /// dB: the knee is about this far under full scale.
    pub drive: f64,
    /// Lopsided's alone: how far off centre, `β = k·b`.
    pub bias: f64,
    /// dB.
    pub output: f64,
    /// Per cent driven, 0 to 100.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s =
            Settings { on: true, voicing: Voicing::Soft, drive: 0.0, bias: 0.0, output: 0.0, mix: 0.0 };
        for c in CONTROLS {
            s.put(c.id, c.default);
        }
        s
    }
}

impl Settings {
    /// The value of a control, by its id.
    pub fn get(&self, id: &str) -> Option<f64> {
        Some(match id {
            "in" => f64::from(u8::from(self.on)),
            "voicing" => self.voicing as usize as f64,
            "drive" => self.drive,
            "bias" => self.bias,
            "output" => self.output,
            "mix" => self.mix,
            _ => return None,
        })
    }

    /// Sets a control by its id, held to its range. False if there's none such.
    pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
        match dsp_control::find(CONTROLS, id) {
            Some(c) => self.put(id, c.clamp(v)),
            None => false,
        }
    }

    /// Every control held to its range.
    pub fn held(&self) -> Settings {
        let mut s = *self;
        for c in CONTROLS {
            let v = s.get(c.id).unwrap_or(c.default);
            s.put(c.id, c.clamp(v));
        }
        s
    }

    fn put(&mut self, id: &str, v: f64) -> bool {
        match id {
            "in" => self.on = v >= 0.5,
            "voicing" => self.voicing = Voicing::ALL[(v as usize).min(Voicing::ALL.len() - 1)],
            "drive" => self.drive = v,
            "bias" => self.bias = v,
            "output" => self.output = v,
            "mix" => self.mix = v,
            _ => return false,
        }
        true
    }

    fn bend(&self) -> Bend {
        let bias = if self.voicing == Voicing::Lopsided { self.bias } else { 0.0 };
        Bend { voicing: self.voicing, bias }
    }
}

/// The curve in force, and its bias: what a crossfade goes between. Only lopsided has a bias, so
/// moving the knob under another voicing fades nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bend {
    voicing: Voicing,
    bias: f64,
}

impl Bend {
    #[inline]
    fn f(&self, k: f64, x: f64) -> f64 {
        match self.voicing {
            Voicing::Soft => curve::soft(k, x),
            Voicing::Lopsided => curve::offset_tanh(k, self.bias / k, x),
            Voicing::Hard => curve::hard(k, x),
            Voicing::Fold => curve::fold(k, x),
        }
    }

    #[inline]
    fn anti(&self, k: f64, x: f64) -> f64 {
        match self.voicing {
            Voicing::Soft => curve::soft_anti(k, x),
            Voicing::Lopsided => curve::offset_tanh_anti(k, self.bias / k, x),
            Voicing::Hard => curve::hard_anti(k, x),
            Voicing::Fold => curve::fold_anti(k, x),
        }
    }

    /// [`curve::average`] of this curve at `k`.
    #[inline]
    fn average(&self, k: f64, last: f64, at_last: Option<f64>, u: f64) -> (f64, Option<f64>) {
        curve::average(|x| self.f(k, x), |x| self.anti(k, x), last, at_last, u)
    }

    fn blocked(&self) -> bool {
        self.voicing == Voicing::Lopsided
    }
}

/// From the rate up to 8×.
#[derive(Clone, Copy, Debug, Default)]
struct Over([Up; 3]);

impl Over {
    #[inline]
    fn eight(&mut self, x: f64) -> [f64; OVER] {
        let [first, second, third] = &mut self.0;
        let (a, b) = first.one(x);
        let ((c, d), (e, f)) = (second.one(a), second.one(b));
        let [g, h, i, j] = [c, d, e, f].map(|v| third.one(v));
        [g.0, g.1, h.0, h.1, i.0, i.1, j.0, j.1]
    }
}

/// From 8× the rate down to it.
#[derive(Clone, Copy, Debug, Default)]
struct Back([Down; 3]);

impl Back {
    #[inline]
    fn one(&mut self, v: [f64; OVER]) -> f64 {
        let [first, second, third] = &mut self.0;
        let [a, b, c, d] = [0, 2, 4, 6].map(|i| first.pair(v[i], v[i + 1]));
        let (e, f) = (second.pair(a, b), second.pair(c, d));
        third.pair(e, f)
    }
}

/// One channel's memory.
#[derive(Clone, Copy, Debug, Default)]
struct Channel {
    over: Over,
    /// The driven sound down, and the dry, which takes the same trip so the two blend in phase.
    wet: Back,
    dry: Back,
    /// The last sample bent, at 8×.
    last: f64,
    /// The antiderivative there, by the curve and drive it was worked at: only for speed.
    known: Option<f64>,
    known_by: Option<(Bend, f64)>,
    /// The DC blocker's last input and output, at 8×.
    hp: [f64; 2],
}

impl Channel {
    /// One sample in: the dry and the driven out.
    #[inline]
    fn tick(&mut self, x: f64, k: f64, (from, to, t): (Bend, Bend, f64), hp: &First) -> (f64, f64) {
        let u = self.over.eight(x);
        if self.known_by != Some((to, k)) {
            (self.known, self.known_by) = (None, Some((to, k)));
        }
        let mut w = [0.0; OVER];
        for (w, &u) in w.iter_mut().zip(&u) {
            let (new, at) = to.average(k, self.last, self.known, u);
            self.known = at;
            *w = if t == 1.0 {
                if to.blocked() { self.block(hp, new) } else { new }
            } else {
                let old = from.average(k, self.last, None, u).0;
                let mixed = |a: f64, b: f64| (1.0 - t) * a + t * b;
                match (from.blocked(), to.blocked()) {
                    // Two biases share the blocker, so it never starts again between them.
                    (true, true) => self.block(hp, mixed(old, new)),
                    (true, false) => mixed(self.block(hp, old), new),
                    (false, true) => mixed(old, self.block(hp, new)),
                    (false, false) => mixed(old, new),
                }
            };
            self.last = u;
        }
        if !to.blocked() && t == 1.0 {
            self.hp = [0.0; 2];
        }
        (self.dry.one(u), self.wet.one(w))
    }

    #[inline]
    fn block(&mut self, hp: &First, v: f64) -> f64 {
        let y = hp.b0 * v + hp.b1 * self.hp[0] - hp.a1 * self.hp[1];
        let flush = |v: f64| if v.abs() < FLUSH { 0.0 } else { v };
        self.hp = [flush(v), flush(y)];
        self.hp[1]
    }
}

/// What the last block read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readouts {
    pub in_peak_db: f64,
    pub out_peak_db: f64,
    /// Always 0: nothing here follows a level.
    pub gr_db: f64,
    /// The drive in force at the block's last sample, dB.
    pub drive_db: f64,
    /// The share of the block's samples past the knee, 0 to 1.
    pub bent: f64,
}

/// What a block has read so far.
#[derive(Default)]
struct Tally {
    pin: f64,
    pout: f64,
    bent: usize,
    of: usize,
}

dsp_control::stage!(Drive, Settings, idle);

/// Drive, one or two channels, each on its own: there's no detector to link.
pub struct Drive {
    hp: First,
    channels: [Channel; 2],
    drive: Ramp,
    /// The drive now as a gain: `10^(dB/20)`.
    k: f64,
    bend: Fade<Bend>,
    output: Ramp,
    mix: Ramp,
    on: Fade<bool>,
    sent: Settings,
    readouts: Readouts,
    fresh: bool,
}

impl Drive {
    /// The bias is lopsided's alone ([`dsp_control::Stage::idle`]).
    pub fn idle(s: &Settings, control: &str) -> Option<Wake> {
        (control == "bias" && s.voicing != Voicing::Lopsided)
            .then_some(Wake { control: "voicing", position: "lopsided" })
    }

    /// A Drive at `rate` Hz, at its defaults (in, soft, 12 dB).
    pub fn new(rate: f64) -> Drive {
        let s = Settings::default();
        let (ramp, fade) = (samples(RAMP_S, rate), samples(FADE_S, rate));
        Drive {
            hp: First::highpass(HIGHPASS, rate * OVER as f64),
            channels: [Channel::default(); 2],
            drive: Ramp::new(s.drive, ramp),
            k: db_to_gain(s.drive),
            bend: Fade::new(s.bend(), fade),
            output: Ramp::new(db_to_gain(s.output), ramp),
            mix: Ramp::new(s.mix / 100.0, ramp),
            on: Fade::new(s.on, fade),
            sent: s,
            readouts: Readouts {
                in_peak_db: -300.0,
                out_peak_db: -300.0,
                gr_db: 0.0,
                drive_db: s.drive,
                bent: 0.0,
            },
            fresh: true,
        }
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The drive ramps in dB, the output and
    /// the mix in amplitude, over 5 ms; the voicing, lopsided's bias and In crossfade over 10 ms.
    /// Allocates nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        let (output, mix) = (db_to_gain(s.output), s.mix / 100.0);
        if self.fresh {
            self.drive.jump(s.drive);
            self.k = db_to_gain(s.drive);
            self.output.jump(output);
            self.mix.jump(mix);
            self.bend.jump(s.bend());
            self.on.jump(s.on);
            return;
        }
        for (ramp, to) in [(&mut self.drive, s.drive), (&mut self.output, output), (&mut self.mix, mix)] {
            if to != ramp.target() {
                ramp.retarget(to);
            }
        }
        self.bend.set(s.bend());
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Drive::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.drive.done() && self.output.done() && self.mix.done() && self.bend.done() && self.on.done()
    }

    /// What a chain has to know of it, as last set: out, it isn't late.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        // The blocker's, counted at 8×.
        let blocker = |db: f64| {
            if s.voicing == Voicing::Lopsided { ring(self.hp.a1, db).div_ceil(OVER) } else { 0 }
        };
        Facts {
            latency: LATENCY,
            tail: RING + blocker(TAIL_DB),
            memory: Memory::Short(REACH + blocker(MEMORY_DB)),
            mark: Mark::Above(-s.drive),
            aliasing: Aliasing::Fault,
            ..Facts::THROUGH
        }
    }

    pub fn readouts(&self) -> Readouts {
        self.readouts
    }

    /// One channel, in place.
    pub fn process(&mut self, x: &mut [f64]) {
        let mut t = Tally::default();
        for v in x.iter_mut() {
            [*v] = self.tick([*v], &mut t);
        }
        self.read(t);
    }

    /// Two channels, in place.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        let mut t = Tally::default();
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            [*a, *b] = self.tick([*a, *b], &mut t);
        }
        self.read(t);
    }

    fn read(&mut self, t: Tally) {
        self.readouts = Readouts {
            in_peak_db: gain_to_db_floored(t.pin),
            out_peak_db: gain_to_db_floored(t.pout),
            gr_db: 0.0,
            drive_db: self.drive.now(),
            bent: if t.of == 0 { 0.0 } else { t.bent as f64 / t.of as f64 },
        };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], tally: &mut Tally) -> [f64; C] {
        self.fresh = false;
        if !self.drive.done() {
            self.k = db_to_gain(self.drive.advance());
        }
        let k = self.k;
        let bend = self.bend.advance();
        let (output, mix) = (self.output.advance(), self.mix.advance());
        let (from, to, t) = self.on.advance();
        let mut y = x;
        for c in 0..C {
            let (dry, wet) = self.channels[c].tick(x[c], k, bend, &self.hp);
            // All of one is that one to the bit.
            let blend = if mix == 0.0 {
                dry
            } else if mix == 1.0 {
                wet
            } else {
                (1.0 - mix) * dry + mix * wet
            };
            let driven = blend * output;
            let pick = |on: bool| if on { driven } else { x[c] };
            y[c] = if t == 1.0 { pick(to) } else { (1.0 - t) * pick(from) + t * pick(to) };
            tally.pin = tally.pin.max(x[c].abs());
            tally.pout = tally.pout.max(y[c].abs());
            tally.bent += usize::from(x[c].abs() * k > 1.0);
            tally.of += 1;
        }
        y
    }
}
