//! What a chain runs and what it has to know: [`Stage`] and [`Facts`] (2026-12-23, step 1 of
//! `../dexter-family/SURVEY-effects-2026-12-17.md`, section 7, for futz and lunchbox). Every shaping
//! unit already had these methods by hand; the trait is their shape, so a chain can hold any of
//! them. No readouts: what a unit reads is its own.
//!
//! Only for a unit that's fed blocks and gives back as many samples as it got. What looks ahead,
//! changes a length or needs the whole file first isn't one.

/// A unit in a chain: made at a rate, set by value, run in place a block at a time, the same bits at
/// any size of block. [`stage!`](crate::stage!) writes it for a unit that has the methods already.
pub trait Stage {
    type Settings: Copy;
    /// One at `rate` Hz, at its defaults.
    fn make(rate: f64) -> Self;
    /// New settings, held to their ranges, in force from the next block's first sample. One that has
    /// run nothing yet takes them at once; later, it moves to them so nothing clicks.
    fn set(&mut self, s: &Self::Settings);
    fn settings(&self) -> Self::Settings;
    /// One channel, in place.
    fn process(&mut self, x: &mut [f64]);
    /// Two channels, in place.
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]);
    /// What a chain has to know of it, as it's now set and once it has settled there. Declared, never
    /// measured here: a unit's tests hold it to them (`analyze_probe::facts_hold`).
    fn facts(&self) -> Facts;
    /// The next sample in is the file's sample `n`, its first being 0. Before anything is run, by whoever
    /// runs a part of a file and not the whole: a unit that goes by a sample's number, as a hold's edges or
    /// a dither do, then gives the part what it gave the whole ([`Memory::Short`]). Nothing to any other.
    fn start_at(&mut self, _n: u64) {}
    /// Whether a control does nothing under these settings, whatever it's set to, and what would wake it.
    /// Not asked of a unit that's out, where nothing does. A unit that doesn't say is never idle.
    fn idle(_s: &Self::Settings, _control: &str) -> Option<Wake> {
        None
    }
    /// The most a control does at `rate`, where that's less than its range: past it the sound is the same.
    /// [`Control::within`](crate::Control::within) has the words. `None` where the range is all there.
    fn most(_rate: f64, _control: &str) -> Option<f64> {
        None
    }
}

/// What makes an idle control do something: a switch, and the position of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wake {
    pub control: &'static str,
    pub position: &'static str,
}

/// What a chain, or a measurement, has to know of a unit. They go with its settings: a unit that's
/// switched out is [`Facts::THROUGH`], whatever it is when it's in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    pub channels: Channels,
    /// Whether it may run on JACK's thread: nothing allocates, locks or makes a syscall.
    pub live_safe: bool,
    /// How many samples late the sound comes out, to the nearest: what a runner takes off, so a print
    /// lines up with what it came from.
    pub latency: usize,
    /// How many samples it goes on after the sound ends, the latency taken off, until what's left is
    /// [`TAIL_DB`] under the loudest there was: at most.
    pub tail: usize,
    pub memory: Memory,
    pub mark: Mark,
    pub aliasing: Aliasing,
}

impl Facts {
    /// A unit that's out, its input to the bit; or in and no more than a steady gain.
    pub const THROUGH: Facts = Facts {
        channels: Channels::Either,
        live_safe: true,
        latency: 0,
        tail: 0,
        memory: Memory::None,
        mark: Mark::Passes,
        aliasing: Aliasing::None,
    };

    /// A part that makes a signal, or counts, rather than passing a sound on (2026-12-23, for lunchbox's
    /// parts): an oscillator, an envelope, a clock. What it gives hangs on all that came before, and there's
    /// no mark in it to find. A tail of 0, since it ends when it's no longer called: one with a tail says so.
    pub const SOURCE: Facts =
        Facts { channels: Channels::One, memory: Memory::FromStart, mark: Mark::Off, ..Facts::THROUGH };
}

/// How many channels it takes, and gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channels {
    /// One, by [`Stage::process`].
    One,
    /// Two, by [`Stage::process2`].
    Two,
    /// One or two.
    Either,
    /// One in and two out, by [`Stage::process2`] with the one in both.
    OneToTwo,
}

/// How much of what it was fed before a place it needs, to give there what it would have given in the
/// whole file, to 32-bit float.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Memory {
    /// Nothing: each sample is worked out alone.
    None,
    /// This many samples, at most, once it's told where it starts ([`Stage::start_at`]).
    Short(usize),
    /// All of it, or no figure is promised: a part is printed by running from the file's start.
    FromStart,
}

/// What becomes of the chirp a measurement lines a file up by: `analyze-bench`'s sync mark, 2 to 8 kHz
/// at −20 dBFS.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mark {
    /// It's found where the latency says, or a sample either side.
    Passes,
    /// It can't be counted on.
    Off,
    /// It can't be counted on once it's louder than this, in dBFS.
    Above(f64),
}

impl Mark {
    /// For something linear, by its gain and its phase (radians) at a frequency in Hz: it passes if from 2
    /// to 8 kHz the gain keeps within 6 dB, and nothing is later or sooner than a sample.
    pub fn of(rate: f64, response: impl Fn(f64) -> (f64, f64)) -> Mark {
        use std::f64::consts::{PI, TAU};
        const APART: f64 = 0.01;
        let (mut lo, mut hi, mut late) = (f64::MAX, 0.0f64, 0.0f64);
        for k in 0..=12 {
            let hz = 2000.0 * libm::exp2(k as f64 / 6.0);
            let ((gain, phase), (_, next)) = (response(hz), response(hz * (1.0 + APART)));
            let turned = (phase - next + PI).rem_euclid(TAU) - PI;
            (lo, hi, late) =
                (lo.min(gain), hi.max(gain), late.max((turned * rate / (TAU * APART * hz)).abs()));
        }
        if lo > 0.0 && hi <= 2.0 * lo && late <= 1.0 { Mark::Passes } else { Mark::Off }
    }
}

/// What it means if something folds back from over half the rate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aliasing {
    /// It makes no frequency that didn't go in, so nothing can.
    None,
    /// A fault, held under a ceiling by the unit's tests.
    Fault,
    /// The effect itself.
    Effect,
}

/// Where a tail is over, dB against the loudest there was.
pub const TAIL_DB: f64 = -60.0;

/// Where a memory is over, dB: under what 32-bit float can tell from full scale (−144).
pub const MEMORY_DB: f64 = -150.0;

/// How many samples something multiplied by `pole` at each takes to change by `db` (below 0): how long
/// a filter rings, by its slowest pole's size. None, for a pole of 0. `pole` is under 1.
pub fn ring(pole: f64, db: f64) -> usize {
    if pole == 0.0 { 0 } else { libm::ceil(db / (20.0 * libm::log10(pole.abs()))) as usize }
}

/// Writes [`Stage`] for a unit that has `new(rate)`, `set`, `settings`, `process`, `process2` and
/// `facts` of its own: `dsp_control::stage!(Eq, Settings);`. One with an `idle`, a `most` or a `start_at`
/// says so: `stage!(Drive, Settings, idle);`.
#[macro_export]
macro_rules! stage {
    (@ $unit:ty, $settings:ty, idle) => {
        fn idle(s: &$settings, control: &str) -> Option<$crate::Wake> {
            <$unit>::idle(s, control)
        }
    };
    (@ $unit:ty, $settings:ty, start_at) => {
        fn start_at(&mut self, n: u64) {
            <$unit>::start_at(self, n);
        }
    };
    (@ $unit:ty, $settings:ty, most) => {
        fn most(rate: f64, control: &str) -> Option<f64> {
            <$unit>::most(rate, control)
        }
    };
    ($unit:ty, $settings:ty $(, $more:ident)*) => {
        impl $crate::Stage for $unit {
            type Settings = $settings;
            fn make(rate: f64) -> $unit {
                <$unit>::new(rate)
            }
            fn set(&mut self, s: &$settings) {
                <$unit>::set(self, s);
            }
            fn settings(&self) -> $settings {
                <$unit>::settings(self)
            }
            fn process(&mut self, x: &mut [f64]) {
                <$unit>::process(self, x);
            }
            fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
                <$unit>::process2(self, l, r);
            }
            fn facts(&self) -> $crate::Facts {
                <$unit>::facts(self)
            }
            $($crate::stage!(@ $unit, $settings, $more);)*
        }
    };
}

/// Writes `set_by_id` and `held` for a unit's settings, from its controls and its own `get` and `put`:
/// `dsp_control::by_id!(Settings, CONTROLS);`. `put(&mut self, id, v)` takes a value already in its range,
/// and is false if there's no such control.
#[macro_export]
macro_rules! by_id {
    ($settings:ty, $controls:expr) => {
        impl $settings {
            /// Sets a control by its id, held to its range. False if there's none such.
            pub fn set_by_id(&mut self, id: &str, v: f64) -> bool {
                match $crate::find($controls, id) {
                    Some(c) => self.put(id, c.clamp(v)),
                    None => false,
                }
            }

            /// Every control held to its range.
            pub fn held(&self) -> $settings {
                let mut s = *self;
                for c in $controls {
                    let v = s.get(c.id).unwrap_or(c.default);
                    s.put(c.id, c.clamp(v));
                }
                s
            }
        }
    };
}
