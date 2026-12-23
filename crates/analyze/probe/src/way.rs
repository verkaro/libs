//! What a probe is played through: a unit in-process, or whatever reads one file and writes another
//! (`files`). Everything over this, the gates and the readings, is the same for both.

use analyze_testkit::rigs::{self, Unit};

use crate::FLOOR_DB;
use crate::gates::Gate;

/// What came back of a probe: as many channels as were played, each as long.
pub(crate) struct Back {
    pub y: Vec<Vec<f64>>,
    /// How many samples really came back, which may be more or fewer than are in `y`.
    pub got: usize,
    /// The least level that can be told from nothing, dBFS.
    pub abs: f64,
    /// The least that can be told from beside the loudest thing in it, dB.
    pub rel: f64,
}

/// What a way with files between found of them. In-process, nothing.
#[derive(Default)]
pub(crate) struct Between {
    pub mark: Option<Gate>,
    /// What the mark left ringing when a probe began, if it did.
    pub ringing: Option<String>,
    pub length: Option<Gate>,
}

pub(crate) trait Way {
    /// `x`, a channel or two, through a fresh process. `name` is this probe's alone.
    fn play(&mut self, name: &str, x: &[&[f64]]) -> Result<Back, String>;

    /// Whether it takes two channels.
    fn two(&self) -> bool {
        true
    }

    /// How far apart two runs may be and still be the same, dB: `None` is to the bit.
    fn same_within(&self) -> Option<f64> {
        None
    }

    /// Whether the probes are only being made, so there's nothing yet to read.
    fn only_making(&self) -> bool {
        false
    }

    fn between(&mut self) -> Result<Between, String> {
        Ok(Between::default())
    }

    /// The rigs that need the unit itself.
    fn blocks(&mut self, _l: &[f64], _r: &[f64]) -> Result<bool, String> {
        Err("a file has no blocks: it's the unit's own tests that say".into())
    }
    fn linked(&mut self, _x: &[f64]) -> Result<bool, String> {
        Err("the reduction can't be read off a file: it's the unit's own tests that say".into())
    }
}

/// A unit, made afresh for each probe.
pub(crate) struct Units<F>(pub F);

impl<U: Unit, F: Fn() -> U> Way for Units<F> {
    /// 1,024 samples at a time.
    fn play(&mut self, _: &str, x: &[&[f64]]) -> Result<Back, String> {
        let mut u = (self.0)();
        let mut y: Vec<Vec<f64>> = x.iter().map(|x| x.to_vec()).collect();
        match &mut y[..] {
            [l, r] => l.chunks_mut(1024).zip(r.chunks_mut(1024)).for_each(|(l, r)| u.process2(l, r)),
            [x] => x.chunks_mut(1024).for_each(|b| u.process(b)),
            _ => unreachable!("a probe is one channel or two"),
        }
        Ok(Back { got: x[0].len(), y, abs: FLOOR_DB, rel: FLOOR_DB })
    }

    fn blocks(&mut self, l: &[f64], r: &[f64]) -> Result<bool, String> {
        Ok(rigs::try_blocks(&self.0, |_, _| {}, l, r).is_ok())
    }

    fn linked(&mut self, x: &[f64]) -> Result<bool, String> {
        Ok(rigs::try_linked(&self.0, x).is_ok())
    }
}
