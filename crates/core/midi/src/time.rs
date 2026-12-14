//! Ticks against frames. Every answer is worked from the start in whole numbers, never summed a
//! period at a time, so a long song doesn't drift and the period's size changes nothing.

/// A tempo as a Standard MIDI File has it: microseconds a quarter note.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tempo(u32);

impl Tempo {
    /// 120 a minute.
    pub const DEFAULT: Tempo = Tempo(500_000);
    /// The longest a file's three bytes can say.
    const MAX: u32 = 0xFF_FFFF;

    /// From microseconds a quarter; `None` outside 1 to 16777215.
    pub fn from_us(us: u32) -> Option<Tempo> {
        (1..=Tempo::MAX).contains(&us).then_some(Tempo(us))
    }

    /// The nearest to `bpm` quarter notes a minute; `None` if a file couldn't say it.
    pub fn from_bpm(bpm: f64) -> Option<Tempo> {
        let us = (60_000_000.0 / bpm).round();
        (1.0..=f64::from(Tempo::MAX)).contains(&us).then_some(Tempo(us as u32))
    }

    pub fn us(self) -> u32 {
        self.0
    }

    /// For showing.
    pub fn bpm(self) -> f64 {
        60_000_000.0 / f64::from(self.0)
    }
}

/// One tempo at one rate and resolution, from tick 0 at frame 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timebase {
    rate: u32,
    ppq: u16,
    tempo: Tempo,
}

impl Timebase {
    /// `rate` frames a second and `ppq` ticks a quarter note; `None` if either is 0.
    pub fn new(rate: u32, ppq: u16, tempo: Tempo) -> Option<Timebase> {
        (rate > 0 && ppq > 0).then_some(Timebase { rate, ppq, tempo })
    }

    /// The last tick that has begun by `frame`.
    pub fn tick_at(&self, frame: u64) -> u64 {
        let (num, den) = self.ratio();
        (u128::from(frame) * num / den) as u64
    }

    /// The first frame at which `tick` has begun.
    pub fn frame_of(&self, tick: u64) -> u64 {
        let (num, den) = self.ratio();
        (u128::from(tick) * den).div_ceil(num) as u64
    }

    /// Ticks a frame, as a fraction.
    fn ratio(&self) -> (u128, u128) {
        (u128::from(self.ppq) * 1_000_000, u128::from(self.rate) * u128::from(self.tempo.us()))
    }
}
