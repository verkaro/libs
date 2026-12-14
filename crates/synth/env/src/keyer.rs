//! An organ key's keyer (2026-12-14, for solana, the string ensemble synth): a level that
//! rises while the key is held and falls when it's let go, by the same number of dB each
//! sample, so it sounds even all the way.
//!
//! dB have no nothing, so there's a floor, [`FLOOR_DB`]: the rise starts there, and a level
//! that falls below it is at rest, at 0. A time is the whole way, floor to full or back. A key
//! pressed again while it's falling rises from where it is.

use core_units::db_to_gain;

/// Where a key's level starts from and is let go to.
pub const FLOOR_DB: f64 = -60.0;

/// A key's rise and fall as ratios a sample: worked out when a knob moves, shared by all keys.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    up: f64,
    down: f64,
    floor: f64,
}

impl Rates {
    /// Times in seconds at `rate` samples a second. A time under a sample is one sample: an
    /// instrument holds its times long enough not to click.
    pub fn new(attack: f64, release: f64, rate: f64) -> Rates {
        let db = |secs: f64| -FLOOR_DB / (secs * rate).max(1.0);
        Rates { up: db_to_gain(db(attack)), down: db_to_gain(-db(release)), floor: db_to_gain(FLOOR_DB) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Rest,
    /// Held: rising, then full.
    Held,
    /// Let go: falling.
    Falling,
}

/// One key's level, a gain from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Keyer {
    gain: f64,
    stage: Stage,
}

impl Keyer {
    /// The key goes down.
    pub fn press(&mut self) {
        self.stage = Stage::Held;
    }

    /// The key comes up.
    pub fn release(&mut self) {
        if self.stage == Stage::Held {
            self.stage = Stage::Falling;
        }
    }

    /// At nothing, at once.
    pub fn reset(&mut self) {
        *self = Keyer::default();
    }

    pub fn level(&self) -> f64 {
        self.gain
    }

    /// Whether nothing is sounding through it.
    pub fn at_rest(&self) -> bool {
        self.stage == Stage::Rest
    }

    /// The next sample's level.
    #[inline]
    pub fn advance(&mut self, r: &Rates) -> f64 {
        match self.stage {
            Stage::Rest => {}
            Stage::Held => {
                self.gain = if self.gain < r.floor { r.floor } else { (self.gain * r.up).min(1.0) };
            }
            Stage::Falling => {
                self.gain *= r.down;
                if self.gain < r.floor {
                    (self.gain, self.stage) = (0.0, Stage::Rest);
                }
            }
        }
        self.gain
    }
}
