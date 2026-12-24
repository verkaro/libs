//! The chorus: each side as it came in, with a copy of itself swept round a delay, a little duller, the two
//! sides' sweeps opposed. At its defaults it's solana's ([`crate::parts::chorus`]).
//!
//! A sweep of `a` seconds at `f` Hz bends the copy's pitch by up to `2π f a`: 15 cents at the defaults.
//!
//! - **Two channels.** One alone is the left: a chain has to fold or widen first ([`Facts::channels`]).
//! - **Not late:** the sound as it came in is there at once. With the mix all copy, it's the copy's own delay
//!   that's heard, and that's the effect.
//! - **The sweep is held to the delay it goes round,** which can't reach the sound itself.

use dsp_control::lfo::Lfo;
use dsp_control::{
    Aliasing, Channels, Control, FADE_S, Facts, Fade, MEMORY_DB, Mark, Memory, Ramp, Scale, Shows, TAIL_DB,
    Unit, ring, samples,
};

use crate::blend::{Blend, Peaks, fade, retarget};
use crate::parts::chorus::{BASE_SECS, Copies, DARK_HZ, Dark, HZ, SWEEP_SECS};
use crate::{CHORUS_START, DELAY_SECS, row, start};

#[cfg(test)]
mod tests;

const MAX_BASE_SECS: f64 = 0.030;
const MAX_SWEEP_SECS: f64 = 0.010;

const CONTROLS: &[Control] = &[
    row::switch("in", "ON", "The chorus in, or out and the sound left as it was", &["out", "in"], 1.0),
    row::value(
        [
            "rate",
            "RATE",
            "How often the copy's pitch goes up and down: slow is a drift, over 3 Hz or so a wobble",
        ],
        (0.05, 5.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::itself(Shows::Rate),
        HZ,
    ),
    row::value(
        [
            "sweep",
            "SWEEP",
            "How far the copy's delay goes either way: more is further out of tune, and so is a faster rate. It goes \
             no further than the base",
        ],
        (0.0, MAX_SWEEP_SECS),
        Scale::Linear,
        (0.000_1, 0.001),
        Unit::itself(Shows::Seconds),
        SWEEP_SECS,
    ),
    row::value(
        [
            "base",
            "BASE",
            "How late the copy is, about: short is hollow and close to the sound, long is a second player",
        ],
        (0.005, MAX_BASE_SECS),
        Scale::Linear,
        (0.000_5, 0.005),
        Unit::itself(Shows::Seconds),
        BASE_SECS,
    ),
    row::value(
        ["dark", "DARK", "Where the copy's treble falls away: lower is softer, and sits behind the sound"],
        (2_000.0, 20_000.0),
        Scale::Log,
        (1.0 / 12.0, 1.0),
        Unit::Hz,
        DARK_HZ,
    ),
    row::mix(
        "How much of what's heard is the copy: 50 % is the widest chorus, 100 % the copy alone, a vibrato, and \
         0 % the sound as it came in",
        50.0,
    ),
];

/// The chorus' controls.
pub fn controls() -> &'static [Control] {
    CONTROLS
}

/// The chorus' settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    pub on: bool,
    /// Hz.
    pub rate: f64,
    /// Seconds, either way.
    pub sweep: f64,
    /// Seconds.
    pub base: f64,
    /// Hz.
    pub dark: f64,
    /// Per cent the copy, 0 to 100, equal in power.
    pub mix: f64,
}

impl Default for Settings {
    fn default() -> Settings {
        let mut s = Settings { on: true, rate: 0.0, sweep: 0.0, base: 0.0, dark: 0.0, mix: 0.0 };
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
            "rate" => self.rate,
            "sweep" => self.sweep,
            "base" => self.base,
            "dark" => self.dark,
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
            "rate" => self.rate = v,
            "sweep" => self.sweep = v,
            "base" => self.base = v,
            "dark" => self.dark = v,
            "mix" => self.mix = v,
            _ => return false,
        }
        true
    }
}

/// What the last block read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Readouts {
    pub in_peak_db: f64,
    pub out_peak_db: f64,
    /// Always 0: nothing here follows a level.
    pub gr_db: f64,
    /// Where in its cycle the sweep was at the block's last sample, 0 to 1.
    pub phase: f64,
    /// Each side's delay there, ms.
    pub delay_ms: [f64; 2],
}

dsp_control::stage!(Chorus, Settings, start_at);

/// The chorus.
pub struct Chorus {
    rate: f64,
    copies: Copies,
    lfo: Lfo,
    /// Seconds.
    base: Ramp,
    sweep: Ramp,
    blend: Blend,
    on: Fade<bool>,
    sent: Settings,
    /// The LFO's place at the last sample.
    place: f64,
    readouts: Readouts,
    fresh: bool,
}

/// The sweep in force, in what `base` is in: no further than leaves the delay the sample [`dsp_delay`] has
/// to have.
#[inline]
fn reach(base: f64, sweep: f64, rate: f64) -> f64 {
    sweep.min(base - dsp_delay::MIN / rate)
}

impl Chorus {
    /// A chorus at `rate` Hz, at its defaults, its seed 0, the next sample the sound's first.
    pub fn new(rate: f64) -> Chorus {
        let s = Settings::default();
        let slow = samples(DELAY_SECS, rate);
        Chorus {
            rate,
            copies: Copies::new((MAX_BASE_SECS + MAX_SWEEP_SECS) * rate, s.dark, rate),
            lfo: Lfo::new(s.rate, start(0, CHORUS_START), rate),
            base: Ramp::new(s.base, slow),
            sweep: Ramp::new(s.sweep, slow),
            blend: Blend::new(s.mix, rate),
            on: Fade::new(s.on, samples(FADE_S, rate)),
            sent: s,
            place: 0.0,
            readouts: Readouts {
                in_peak_db: -300.0,
                out_peak_db: -300.0,
                gr_db: 0.0,
                phase: 0.0,
                delay_ms: [0.0; 2],
            },
            fresh: true,
        }
    }

    /// What says where the sweep starts: the recipe's seed. Before anything is run.
    pub fn seed(&mut self, seed: u64) {
        self.lfo.start(start(seed, CHORUS_START));
    }

    /// The next sample in is the sound's sample `n`, its first being 0: so a part run alone is swept as
    /// the whole is, if the rate was steady before. Before anything is run, and started early by what
    /// [`Chorus::facts`] says it remembers.
    pub fn start_at(&mut self, n: u64) {
        self.lfo.start_at(n);
    }

    /// New settings, held to their ranges, in force from the first sample of the next `process`.
    /// A unit that has run nothing yet takes them at once. The rate glides over 10 ms, the sweep and the base
    /// move over half a second, the mix ramps over 5 ms, and the rest crossfade over 10 ms. Allocates
    /// nothing; may run on the audio thread.
    pub fn set(&mut self, s: &Settings) {
        let s = s.held();
        self.sent = s;
        if self.fresh {
            self.lfo.jump(s.rate);
            self.base.jump(s.base);
            self.sweep.jump(s.sweep);
            self.copies.dark.corner.jump(s.dark);
            self.blend.jump(s.mix);
            self.on.jump(s.on);
            return;
        }
        self.lfo.retarget(s.rate);
        retarget(&mut self.base, s.base);
        retarget(&mut self.sweep, s.sweep);
        self.copies.dark.corner.set(s.dark);
        self.blend.set(s.mix);
        self.on.set(s.on);
    }

    /// The settings last sent, held: in force once [`Chorus::settled`].
    pub fn settings(&self) -> Settings {
        self.sent
    }

    /// Whether every ramp, glide and crossfade has ended and nothing waits.
    pub fn settled(&self) -> bool {
        self.lfo.done()
            && self.base.done()
            && self.sweep.done()
            && self.copies.dark.corner.done()
            && self.blend.done()
            && self.on.done()
    }

    /// What a chain has to know of it, as last set.
    pub fn facts(&self) -> Facts {
        let s = &self.sent;
        if !s.on {
            return Facts::THROUGH;
        }
        // The furthest back a line is read, the two samples past it that a read takes, and the low-pass
        // before it; 20 dB more, since its two poles are a pair.
        let back = libm::ceil((s.base + reach(s.base, s.sweep, self.rate)) * self.rate) as usize + 2;
        let dark = |db: f64| back + ring(Dark::filter(s.dark, self.rate).pole(), db - 20.0);
        Facts {
            channels: Channels::Two,
            tail: dark(TAIL_DB),
            memory: Memory::Short(dark(MEMORY_DB)),
            mark: Mark::Off,
            // What a moving read leaves of the images either side of it.
            aliasing: Aliasing::Fault,
            ..Facts::THROUGH
        }
    }

    pub fn readouts(&self) -> Readouts {
        self.readouts
    }

    /// One channel, in place: the left.
    pub fn process(&mut self, x: &mut [f64]) {
        let mut peaks = Peaks::default();
        for v in x.iter_mut() {
            [*v] = self.tick([*v], &mut peaks);
        }
        self.read(peaks);
    }

    /// Two channels, in place.
    pub fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        let mut peaks = Peaks::default();
        for (a, b) in l.iter_mut().zip(r.iter_mut()) {
            [*a, *b] = self.tick([*a, *b], &mut peaks);
        }
        self.read(peaks);
    }

    fn read(&mut self, peaks: Peaks) {
        let (in_peak_db, out_peak_db) = peaks.db();
        let delay_ms = self.copies.delays.map(|d| 1000.0 * d / self.rate);
        self.readouts = Readouts { in_peak_db, out_peak_db, gr_db: 0.0, phase: self.place, delay_ms };
    }

    #[inline]
    fn tick<const C: usize>(&mut self, x: [f64; C], peaks: &mut Peaks) -> [f64; C] {
        self.fresh = false;
        self.place = self.lfo.advance().place;
        let base = self.base.advance();
        let sweep = reach(base, self.sweep.advance(), self.rate);
        let copies = self.copies.next(x, self.place, base * self.rate, sweep * self.rate);
        let gains = self.blend.advance();
        let (from, to, t) = self.on.advance();
        let y = std::array::from_fn(|c| {
            let wet = gains.of(x[c], copies[c]);
            let pick = |on: bool| if on { wet } else { x[c] };
            fade(pick(from), pick(to), t)
        });
        peaks.see(&x, &y);
        y
    }
}
