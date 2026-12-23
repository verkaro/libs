//! Which stage of a sequence is on.

use core_rng::{draw, pick};
use dsp_control::{Control, Kind, Scale, Unit};

/// The most stages a sequence has.
pub const STAGES: usize = 64;

/// What a stage's draw is numbered, `core_rng::draw`'s `what`: its own, so that a sequence and random
/// values from the same seed, numbered 0, don't move together.
const STAGE: u64 = 1;

/// The order the stages come in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Dir {
    /// From the first to the last, and round again.
    #[default]
    Forward,
    /// From the last to the first, and round again.
    Backward,
    /// Up and back down, each end once: 0 1 2 3 2 1 0 1.
    Pendulum,
    /// Any, each as likely, and so sometimes the same one twice. Which depends only on the seed and how
    /// many clocks there have been since the last reset, so a reset plays the same ones again.
    Random { seed: u64 },
}

/// A sequencer's place. Both settings may change as it runs: it goes on from the stage it's on, or the
/// last there is, if there are now fewer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stepper {
    /// How many stages, held to 1 to [`STAGES`].
    pub stages: usize,
    pub dir: Dir,
    at: usize,
    /// Which way it last went.
    up: bool,
    /// Clocks since the first.
    count: u64,
    /// At the first stage, for the clock that plays it.
    waiting: bool,
}

impl Stepper {
    /// What a rack has to know of it.
    pub const FACTS: dsp_control::Facts = dsp_control::Facts::SOURCE;

    pub fn new(stages: usize, dir: Dir) -> Stepper {
        Stepper { stages, dir, at: 0, up: true, count: 0, waiting: true }
    }

    /// The next sample: the stage that's on, from 0, always under `stages`. `clock` and `reset` are
    /// true in the sample where each comes.
    ///
    /// A reset goes to the first stage at once (the last, going backward), and the next clock plays
    /// that stage, whether it's in the same sample or later. So one that comes after its clock, even
    /// by a sample, has the first stage last for that clock and the next.
    #[inline]
    pub fn next(&mut self, clock: bool, reset: bool) -> usize {
        let n = self.stages.clamp(1, STAGES);
        if reset {
            (self.up, self.count, self.waiting) = (true, 0, true);
        }
        if self.waiting {
            self.at = match self.dir {
                Dir::Forward | Dir::Pendulum => 0,
                Dir::Backward => n - 1,
                Dir::Random { seed } => stage(seed, 0, n),
            };
            self.waiting = !clock;
            return self.at;
        }
        self.at = self.at.min(n - 1);
        if clock {
            self.count += 1;
            self.advance(n);
        }
        self.at
    }

    fn advance(&mut self, n: usize) {
        match self.dir {
            Dir::Forward => self.up = true,
            Dir::Backward => self.up = false,
            Dir::Pendulum if self.at == 0 => self.up = true,
            Dir::Pendulum if self.at == n - 1 => self.up = false,
            Dir::Pendulum => {}
            Dir::Random { seed } => {
                self.at = stage(seed, self.count, n);
                return;
            }
        }
        self.at = if self.up { (self.at + 1) % n } else { (self.at + n - 1) % n };
    }
}

fn stage(seed: u64, count: u64, n: usize) -> usize {
    pick(n, None, draw(seed, 0, count, STAGE))
}

const CONTROLS: &[Control] = &[
    Control {
        id: "stages",
        short: "STAGES",
        long: "How many stages the sequence has before it comes round: 8 or 16 for a square phrase, 5 or \
               7 for one that shifts against the beat",
        kind: Kind::Value {
            lo: 1.0,
            hi: STAGES as f64,
            scale: Scale::Linear,
            fine: 1.0,
            coarse: 4.0,
            unit: Unit::Plain,
        },
        default: 8.0,
        detent: 8.0,
    },
    Control {
        id: "direction",
        short: "DIR",
        long: "The order the stages play in: forward, first to last and round again; backward, last to \
               first; pendulum, up and back down without playing either end twice; random, any of them \
               each time, the same ones every time from the same seed",
        kind: Kind::Switch { positions: &["forward", "backward", "pendulum", "random"], ratios: false },
        default: 0.0,
        detent: 0.0,
    },
];

/// A stepper's controls. The directions are in [`Dir`]'s order; the seed is the player's to give.
pub fn controls() -> &'static [Control] {
    CONTROLS
}
