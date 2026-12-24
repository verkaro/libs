//! What both units' tests run them with.

use analyze_testkit::corpus::speech;
use analyze_testkit::signal::sine;
use dsp_control::{Facts, Stage};

pub const RATES: [u32; 3] = [44_100, 48_000, 96_000];

pub fn unit<U: Stage>(rate: u32, s: &U::Settings) -> U {
    let mut u = U::make(f64::from(rate));
    u.set(s);
    u
}

/// Both sides through, a block of 1,024 at a time.
pub fn run<U: Stage>(u: &mut U, l: &[f64], r: &[f64]) -> [Vec<f64>; 2] {
    let (mut l, mut r) = (l.to_vec(), r.to_vec());
    l.chunks_mut(1024).zip(r.chunks_mut(1024)).for_each(|(l, r)| u.process2(l, r));
    [l, r]
}

/// One sound on both sides, through one just made.
pub fn through<U: Stage>(rate: u32, s: &U::Settings, x: &[f64]) -> [Vec<f64>; 2] {
    run(&mut unit::<U>(rate, s), x, x)
}

pub fn voice(rate: u32, secs: f64) -> Vec<f64> {
    speech(110.0, 1.0, secs, 0.2, rate, 5)
}

/// Five notes held, each with its first twelve harmonics, falling: a string machine's sort of chord.
pub fn chord(rate: u32, secs: usize) -> Vec<f64> {
    let n = secs * rate as usize;
    let mut x = vec![0.0; n];
    for note in [110.0, 164.8, 220.0, 261.6, 329.6] {
        for k in 1..=12 {
            let k = f64::from(k);
            let part = sine(note * k, 0.05 / k, n, rate);
            x.iter_mut().zip(part).for_each(|(x, p)| *x += p);
        }
    }
    x
}

/// A unit that isn't told where a part of a file starts, as one with an LFO that's counted can't be: broken
/// on purpose.
pub struct Untold<U>(pub U);

impl<U: Stage> Stage for Untold<U> {
    type Settings = U::Settings;
    fn make(rate: f64) -> Untold<U> {
        Untold(U::make(rate))
    }
    fn set(&mut self, s: &U::Settings) {
        self.0.set(s);
    }
    fn settings(&self) -> U::Settings {
        self.0.settings()
    }
    fn process(&mut self, x: &mut [f64]) {
        self.0.process(x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.0.process2(l, r);
    }
    fn facts(&self) -> Facts {
        self.0.facts()
    }
}
