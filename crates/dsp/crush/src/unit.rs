//! The `Crush` unit: see the crate's header.

use crate::hold::{self, Place};
use crate::quantize::{self, Law};
use core_units::{db_to_gain, gain_to_db_floored};
use dsp_control::{
    Aliasing, Control, FADE_S, Facts, Fade, Kind, Mark, Memory, RAMP_S, Ramp, Scale, Shows, Unit, Wake,
    samples,
};
use dsp_resample::twice::{Down, Up};

#[cfg(test)]
mod specs;
#[cfg(test)]
mod tests;

/// How late the sound comes out, whole samples, at any rate: the round trip to 4× and back. The
/// hold's edges add a quarter of a sample. What it's late by for holding a value, half a hold's
/// length, is the effect and isn't counted.
pub const LATENCY: usize = 6;

/// How long the round trip rings after a sound stops, samples past [`LATENCY`] at any rate, until
/// no step the quantizer has could lift it back over 60 dB down.
const RING: usize = 270;
/// How long until what the round trip was fed is forgotten to `f64`'s last places and not only to
/// 32-bit float: the quantizer turns a last place into a whole step where a value falls between two.
const REACH: usize = 1200;

/// How far up the hold is worked: two doublings.
const OVER: usize = 4;

const ON: &[&str] = &["out", "in"];
const HOLDS: &[&str] = &["off", "on"];
const LAWS: &[&str] = &["off", "linear", "mu-law", "a-law"];
const DITHERS: &[&str] = &["off", "tpdf"];

const CONTROLS: &[Control] = &[
    Control {
        id: "in",
        short: "ON",
        long: "Crush in, or out and the sound left as it was",
        kind: Kind::Switch { positions: ON, ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "hold",
        short: "HOLD",
        long: "Whether the sound is held at a lower rate, which adds tones of its own that move with it, as an old \
               sampler or a toy does; off, only its bits are taken away",
        kind: Kind::Switch { positions: HOLDS, ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "rate",
        short: "RATE",
        long: "How many times a second the sound is looked at: what's over half of it comes back lower, as notes that \
               weren't there. 8 kHz is a telephone's",
        kind: Kind::Value {
            lo: 250.0,
            hi: 20_000.0,
            scale: Scale::Log,
            fine: 1.0 / 12.0,
            coarse: 1.0,
            unit: Unit::Hz,
        },
        default: 8000.0,
        detent: 8000.0,
    },
    Control {
        id: "law",
        short: "LAW",
        long: "How its levels are spaced: linear evenly, so quiet sounds turn to grit first; mu-law and a-law \
               closer together near silence, as a digital phone line has them, so a quiet voice is kept; off \
               rounds nothing",
        kind: Kind::Switch { positions: LAWS, ratios: false },
        default: 1.0,
        detent: 1.0,
    },
    Control {
        id: "bits",
        short: "BITS",
        long: "How fine its levels are, in whole bits: each one fewer is 6 dB more noise. 16 is a CD's, 8 a telephone's; \
               at 1, linear, all that's under half of full scale is silent",
        kind: Kind::Value {
            lo: 1.0,
            hi: 16.0,
            scale: Scale::Linear,
            fine: 1.0,
            coarse: 4.0,
            unit: Unit::Plain,
        },
        default: 8.0,
        detent: 8.0,
    },
    Control {
        id: "dither",
        short: "DITHER",
        long: "A hiss added before the rounding, so what the rounding does is a steady noise and not a grit that \
               follows the sound: tpdf is on",
        kind: Kind::Switch { positions: DITHERS, ratios: false },
        default: 0.0,
        detent: 0.0,
    },
    Control {
        id: "output",
        short: "OUT",
        long: "How loud it comes out, clean and crushed together",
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
        long: "How much of what's heard is crushed: 100 % is all of it, 0 % is the sound as it came in; between, \
               with the hold on, the two are a little apart in time and the top hollows out",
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

/// Crush's controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// Crush's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    pub hold: bool,
    /// Values a second.
    pub rate: f64,
    /// How the steps are spaced; `None` rounds nothing.
    pub law: Option<Law>,
    pub bits: u32,
    pub dither: bool,
    /// dB.
    pub output: f64,
    /// Per cent crushed, 0 to 100.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings {
            on: true,
            hold: true,
            rate: 0.0,
            law: None,
            bits: 0,
            dither: false,
            output: 0.0,
            mix: 0.0,
        };
        for c in CONTROLS {
            s.put(c.id, c.default);
        }
        s
    }
}

/// The laws, by the control's position.
const BY_LAW: [Option<Law>; 4] = [None, Some(Law::Linear), Some(Law::Mu), Some(Law::A)];

impl Settings {
    /// The value of a control, by its id.
    pub fn get(&self, id: &str) -> Option<f64> {
        let switch = |on: bool| f64::from(u8::from(on));
        Some(match id {
            "in" => switch(self.on),
            "hold" => switch(self.hold),
            "rate" => self.rate,
            "law" => BY_LAW.iter().position(|l| *l == self.law)? as f64,
            "bits" => f64::from(self.bits),
            "dither" => switch(self.dither),
            "output" => self.output,
            "mix" => self.mix,
            _ => return None,
        })
    }

    /// Sets a control by its id, held to its range; bits to the nearest whole one. False if there's
    /// none such.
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
            "hold" => self.hold = v >= 0.5,
            "rate" => self.rate = v,
            "law" => self.law = BY_LAW[(v as usize).min(BY_LAW.len() - 1)],
            "bits" => self.bits = libm::round(v) as u32,
            "dither" => self.dither = v >= 0.5,
            "output" => self.output = v,
            "mix" => self.mix = v,
            _ => return false,
        }
        true
    }

    fn steps(&self) -> Option<Steps> {
        self.law.map(|law| Steps { law, bits: self.bits, dither: self.dither })
    }
}

/// The rounding in force: what a crossfade goes between. None at all with the law off, so moving
/// the bits there fades nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Steps {
    law: Law,
    bits: u32,
    dither: bool,
}

/// A value to round, and its number: a held value's, or a sample's with the hold off.
#[derive(Clone, Copy, Debug)]
struct Taken {
    v: f64,
    k: u64,
}

impl Taken {
    #[inline]
    fn rounded(self, steps: Option<Steps>, seed: u64, channel: u64) -> f64 {
        let Some(s) = steps else { return self.v };
        let dither = if s.dither { quantize::dither(seed, channel, self.k) } else { 0.0 };
        quantize::quantize(s.law, s.bits, self.v, dither)
    }
}

/// The last two values held, as one rounding has them, so each is rounded once.
#[derive(Clone, Copy, Debug, Default)]
struct Stairs {
    by: Option<Steps>,
    was: f64,
    now: f64,
}

/// From the rate up to 4×.
#[derive(Clone, Copy, Debug, Default)]
struct Over([Up; 2]);

impl Over {
    #[inline]
    fn four(&mut self, x: f64) -> [f64; OVER] {
        let [first, second] = &mut self.0;
        let (a, b) = first.one(x);
        let ((c, d), (e, f)) = (second.one(a), second.one(b));
        [c, d, e, f]
    }
}

/// From 4× the rate down to it.
#[derive(Clone, Copy, Debug, Default)]
struct Back([Down; 2]);

impl Back {
    #[inline]
    fn one(&mut self, [a, b, c, d]: [f64; OVER]) -> f64 {
        let [first, second] = &mut self.0;
        let (e, f) = (first.pair(a, b), first.pair(c, d));
        second.pair(e, f)
    }
}

/// A value taken at one of a sample's four places: its number, and how long before.
type Edge = Option<(u64, f64)>;

/// One channel's memory.
#[derive(Clone, Copy, Debug, Default)]
struct Channel {
    over: Over,
    /// The held sound down, and the dry, which takes the same trip.
    wet: Back,
    dry: Back,
    /// The last sample at 4×.
    last: f64,
    /// The last two values taken, unrounded: any rounding's stairs can be worked out from them. None
    /// before there's been one, which is 0 and not a 0 to be dithered.
    was: Option<Taken>,
    now: Option<Taken>,
    /// If the last sample at 4× was the first to hold `now`: how long before it that was taken.
    edge: Option<f64>,
    /// The stairs by the rounding faded from, and to.
    from: Stairs,
    to: Stairs,
}

/// What's the same for both channels at a sample.
struct Now {
    seed: u64,
    /// The sample's number.
    n: u64,
    edges: [Edge; OVER],
    steps: (Option<Steps>, Option<Steps>, f64),
}

impl Channel {
    /// One sample in: the dry, the held and the unheld out, both of those rounded.
    #[inline]
    fn tick(&mut self, x: f64, c: u64, at: &Now, tally: &mut Tally, hold: bool) -> (f64, f64, f64) {
        let (from, to, t) = at.steps;
        if self.to.by != to {
            self.from = self.to;
            self.to = self.stairs(to, at.seed, c);
        }
        if t != 1.0 && self.from.by != from {
            self.from = self.stairs(from, at.seed, c);
        }
        let u = self.over.four(x);
        let mut w = [0.0; OVER];
        for ((w, &u), &edge) in w.iter_mut().zip(&u).zip(&at.edges) {
            // The place before this one goes out now, since an edge here changes it too.
            let taken = edge.map(|(k, ago)| (Taken { v: hold::value(self.last, u, ago), k }, ago));
            let out = |s: &mut Stairs, by: Option<Steps>| {
                let mut y = s.now;
                if let Some(ago) = self.edge {
                    y += hold::edge(s.now - s.was, ago).1;
                }
                if let Some((new, ago)) = taken {
                    let new = new.rounded(by, at.seed, c);
                    y += hold::edge(new - s.now, ago).0;
                    (s.was, s.now) = (s.now, new);
                }
                y
            };
            let new = out(&mut self.to, to);
            *w = if t == 1.0 { new } else { fade(out(&mut self.from, from), new, t) };
            self.edge = taken.map(|(_, ago)| ago);
            if let Some((new, _)) = taken {
                (self.was, self.now) = (self.now, Some(new));
                if hold {
                    tally.rounds(new.v, to);
                }
            }
            self.last = u;
        }
        let (dry, held) = (self.dry.one(u), self.wet.one(w));
        let sample = Taken { v: dry, k: at.n };
        if !hold {
            tally.rounds(dry, to);
        }
        let new = sample.rounded(to, at.seed, c);
        let plain = if t == 1.0 { new } else { fade(sample.rounded(from, at.seed, c), new, t) };
        (dry, held, plain)
    }

    fn stairs(&self, by: Option<Steps>, seed: u64, c: u64) -> Stairs {
        let rounded = |t: Option<Taken>| t.map_or(0.0, |t| t.rounded(by, seed, c));
        Stairs { by, was: rounded(self.was), now: rounded(self.now) }
    }
}

#[inline]
fn fade(from: f64, to: f64, t: f64) -> f64 {
    (1.0 - t) * from + t * to
}

/// What the last block read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readouts {
    pub in_peak_db: f64,
    pub out_peak_db: f64,
    /// Always 0: nothing here follows a level.
    pub gr_db: f64,
    /// The hold's rate at the block's last sample, Hz: 0 with the hold off.
    pub rate_hz: f64,
    /// The bits in force there: 0 with the law off.
    pub bits: u32,
    /// The share of the values rounded in the block that were at full scale or past it, 0 to 1: a
    /// value for each the hold took, or with it off for each sample. 0 if there were none.
    pub clipped: f64,
}

/// What a block has read so far.
#[derive(Default)]
struct Tally {
    pin: f64,
    pout: f64,
    clipped: usize,
    of: usize,
}

impl Tally {
    #[inline]
    fn rounds(&mut self, v: f64, by: Option<Steps>) {
        if by.is_some() {
            self.clipped += usize::from(v.abs() >= 1.0);
            self.of += 1;
        }
    }
}

dsp_control::stage!(Crush, Settings, idle, start_at);

/// Crush, one or two channels, each on its own but for the hold, which takes both at once.
pub struct Crush {
    /// Four times the rate, Hz.
    fast: f64,
    seed: u64,
    channels: [Channel; 2],
    /// The next sample's number.
    n: u64,
    /// The hold's place where its rate last changed, and how many samples at 4× on the next is.
    /// With a steady rate from the start, that's the sample's own number.
    anchor: Place,
    since: u64,
    /// The last sample's place, once there's been one.
    place: Option<Place>,
    /// The hold's rate now, and as it glides, in octaves of 1 Hz.
    hz: f64,
    glide: Ramp,
    hold: Fade<bool>,
    steps: Fade<Option<Steps>>,
    output: Ramp,
    mix: Ramp,
    on: Fade<bool>,
    sent: Settings,
    readouts: Readouts,
    fresh: bool,
}

impl Crush {
    /// What does nothing as it's set ([`dsp_control::Stage::idle`]): the rate with the hold off, the bits
    /// and the dither with the law off, the mix with both.
    pub fn idle(s: &Settings, control: &str) -> Option<Wake> {
        match control {
            "rate" if !s.hold => Some(Wake { control: "hold", position: "on" }),
            "bits" | "dither" if s.law.is_none() => Some(Wake { control: "law", position: "linear" }),
            "mix" if !s.hold && s.law.is_none() => Some(Wake { control: "hold", position: "on" }),
            _ => None,
        }
    }

    /// A Crush at `rate` Hz, at its defaults (in, held at 8 kHz, 8 bits, linear, no dither), its seed
    /// 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Crush {
        let s = Settings::default();
        let (ramp, fade) = (samples(RAMP_S, rate), samples(FADE_S, rate));
        Crush {
            fast: rate * OVER as f64,
            seed: 0,
            channels: [Channel::default(); 2],
            n: 0,
            anchor: Place::default(),
            since: 0,
            place: None,
            hz: s.rate,
            glide: Ramp::new(libm::log2(s.rate), ramp),
            hold: Fade::new(s.hold, fade),
            steps: Fade::new(s.steps(), fade),
            output: Ramp::new(db_to_gain(s.output), ramp),
            mix: Ramp::new(s.mix / 100.0, ramp),
            on: Fade::new(s.on, fade),
            sent: s,
            readouts: Readouts {
                in_peak_db: -300.0,
                out_peak_db: -300.0,
                gr_db: 0.0,
                rate_hz: s.rate,
                bits: s.bits,
                clipped: 0.0,
            },
            fresh: true,
        }
    }

    /// What the dither draws from: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.seed = seed;
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone has its
    /// edges and its dither where the whole has them, if the rate was steady before. Before anything is
    /// run, and started early by what [`Crush::facts`] says it remembers.
    pub fn start_at(&mut self, n: u64) {
        (self.n, self.since) = (n, n * OVER as u64);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The hold's rate glides in octaves and the
    /// output and the mix ramp in amplitude, over 5 ms; the rest crossfade over 10 ms. Allocates
    /// nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        let same_rate = s.rate == self.sent.rate;
        self.sent = s;
        let (octaves, output, mix) = (libm::log2(s.rate), db_to_gain(s.output), s.mix / 100.0);
        if self.fresh {
            self.hz = s.rate;
            self.glide.jump(octaves);
            self.output.jump(output);
            self.mix.jump(mix);
            self.hold.jump(s.hold);
            self.steps.jump(s.steps());
            self.on.jump(s.on);
            return;
        }
        if !same_rate {
            self.glide.retarget(octaves);
        }
        for (ramp, to) in [(&mut self.output, output), (&mut self.mix, mix)] {
            if to != ramp.target() {
                ramp.retarget(to);
            }
        }
        self.hold.set(s.hold);
        self.steps.set(s.steps());
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Crush::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.glide.done()
            && self.output.done()
            && self.mix.done()
            && self.hold.done()
            && self.steps.done()
            && self.on.done()
    }

    /// What a chain has to know of it, as last set: out, it isn't late. Its tail is the last value held and
    /// the round trip's ring; with dither its hiss goes on for as long as it's run, and isn't counted.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        // A value held to the end, and an edge's own place at 4×.
        let held = if s.hold { libm::ceil(self.fast / OVER as f64 / s.rate) as usize + 1 } else { 0 };
        let crushed = s.hold || s.law.is_some();
        Facts {
            latency: LATENCY,
            tail: RING + held,
            memory: Memory::Short(REACH + held),
            mark: if crushed { Mark::Off } else { Mark::Passes },
            aliasing: if crushed { Aliasing::Effect } else { Aliasing::None },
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
            rate_hz: if self.hold.target() { self.hz } else { 0.0 },
            bits: self.steps.target().map_or(0, |s| s.bits),
            clipped: if t.of == 0 { 0.0 } else { t.clipped as f64 / t.of as f64 },
        };
    }

    /// Where in this sample's four the hold takes a value.
    #[inline]
    fn edges(&mut self) -> [Edge; OVER] {
        if !self.glide.done() {
            let octaves = self.glide.advance();
            // Counted on from here at the new rate; steady again, it's worked out from here.
            if let Some(place) = self.place {
                (self.anchor, self.since) = (place, 1);
            }
            self.hz = if self.glide.done() { self.sent.rate } else { libm::exp2(octaves) };
        }
        let mut edges = [None; OVER];
        for edge in &mut edges {
            let at = self.anchor.after(self.since, self.hz, self.fast);
            // The first sample of the sound takes a value; the first of a part takes one only if the
            // whole did there.
            let before = match self.place {
                Some(p) => Some(p.k),
                None if self.since == 0 => None,
                None => Some(self.anchor.after(self.since - 1, self.hz, self.fast).k),
            };
            if before != Some(at.k) {
                *edge = Some((at.k, at.ago(self.hz)));
            }
            self.place = Some(at);
            self.since += 1;
        }
        edges
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], tally: &mut Tally) -> [f64; C] {
        self.fresh = false;
        let at = Now { seed: self.seed, n: self.n, edges: self.edges(), steps: self.steps.advance() };
        self.n += 1;
        let (output, mix) = (self.output.advance(), self.mix.advance());
        let (held_from, held_to, held_t) = self.hold.advance();
        let (from, to, t) = self.on.advance();
        let mut y = x;
        for c in 0..C {
            let (dry, held, plain) = self.channels[c].tick(x[c], c as u64, &at, tally, held_to);
            let which = |hold: bool| if hold { held } else { plain };
            let wet =
                if held_t == 1.0 { which(held_to) } else { fade(which(held_from), which(held_to), held_t) };
            // All of one is that one to the bit, and so is any mix of two that are the same.
            let blend = if mix == 0.0 || wet == dry {
                dry
            } else if mix == 1.0 {
                wet
            } else {
                fade(dry, wet, mix)
            };
            let crushed = blend * output;
            let pick = |on: bool| if on { crushed } else { x[c] };
            y[c] = if t == 1.0 { pick(to) } else { fade(pick(from), pick(to), t) };
            tally.pin = tally.pin.max(x[c].abs());
            tally.pout = tally.pout.max(y[c].abs());
        }
        y
    }
}
