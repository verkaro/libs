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
    /// This many samples, at most.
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
/// `facts` of its own: `dsp_control::stage!(Eq, Settings);`.
#[macro_export]
macro_rules! stage {
    ($unit:ty, $settings:ty) => {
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
        }
    };
}
