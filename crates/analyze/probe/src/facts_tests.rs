//! [`facts_hold`] on an echo whose facts are worked out by hand, and on the same echo lying.

use super::facts_hold;
use dsp_control::{Aliasing, Channels, Facts, Mark, Memory, Stage};

const RATE: u32 = 48_000;
/// The echo's time, samples, and what comes back of it each time: 60 dB down after ten, 150 after 25.
const TIME: usize = 50;
const BACK: f64 = 0.5;

/// Late by `late`, and then its own echo, a [`TIME`] behind it, again and again.
struct Echo {
    line: Vec<f64>,
    at: usize,
    late: usize,
    says: Facts,
}

const TRUE: Facts = Facts {
    channels: Channels::One,
    live_safe: true,
    latency: 9,
    tail: 10 * TIME,
    memory: Memory::Short(25 * TIME + 9),
    mark: Mark::Passes,
    aliasing: Aliasing::None,
};

impl Echo {
    fn saying(says: Facts) -> Echo {
        Echo { says, ..Echo::make(RATE as f64) }
    }
}

impl Stage for Echo {
    type Settings = ();
    fn make(_: f64) -> Echo {
        Echo { line: vec![0.0; TIME + 9], at: 0, late: 9, says: TRUE }
    }
    fn set(&mut self, (): &()) {}
    fn settings(&self) {}
    fn process(&mut self, x: &mut [f64]) {
        let n = self.line.len();
        for v in x {
            // The line holds the echoing sound: what's heard is `late` back, what echoes a TIME.
            let wet = *v + BACK * self.line[(self.at + n - TIME) % n];
            *v = self.line[(self.at + n - self.late) % n];
            self.line[self.at] = wet;
            self.at = (self.at + 1) % n;
        }
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        r.copy_from_slice(l);
    }
    fn facts(&self) -> Facts {
        self.says
    }
}

fn said(says: Facts) -> String {
    facts_hold(|| Echo::saying(says), RATE).unwrap_err()
}

#[test]
fn what_is_so_holds() {
    // The mark doesn't get through an echo so near it, so it isn't said to.
    facts_hold(|| Echo::saying(Facts { mark: Mark::Off, ..TRUE }), RATE).unwrap();
    facts_hold(|| Echo::saying(Facts { mark: Mark::Above(-21.0), ..TRUE }), RATE).unwrap();
    facts_hold(|| Echo::saying(Facts { mark: Mark::Off, memory: Memory::FromStart, ..TRUE }), RATE).unwrap();
}

#[test]
fn what_is_not_is_named() {
    let off = Facts { mark: Mark::Off, ..TRUE };
    let tail = said(Facts { tail: 8 * TIME, ..off });
    assert!(tail.contains("a tail of") && tail.contains("it says 400"), "{tail}");
    let memory = said(Facts { memory: Memory::Short(12 * TIME), ..off });
    assert!(memory.contains("begun 600 samples early"), "{memory}");
    let none = said(Facts { memory: Memory::None, ..off });
    assert!(none.contains("begun 0 samples early"), "{none}");
    let mark = said(TRUE);
    assert!(mark.contains("mark"), "{mark}");
    // `process2` was only given the left: with both the same it can't be told, so it holds.
    facts_hold(|| Echo::saying(Facts { channels: Channels::Either, ..off }), RATE).unwrap();
}

/// A plain delay: the mark gets through, and says how late.
struct Late(Vec<f64>, usize, usize);

impl Stage for Late {
    type Settings = ();
    fn make(_: f64) -> Late {
        Late(vec![0.0; 7], 0, 7)
    }
    fn set(&mut self, (): &()) {}
    fn settings(&self) {}
    fn process(&mut self, x: &mut [f64]) {
        for v in x {
            std::mem::swap(v, &mut self.0[self.1]);
            self.1 = (self.1 + 1) % self.0.len();
        }
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        // Wrong on purpose: the right goes by with nothing done to it.
        self.process(l);
        let _ = r;
    }
    fn facts(&self) -> Facts {
        Facts { channels: Channels::One, latency: self.2, memory: Memory::Short(7), ..Facts::THROUGH }
    }
}

#[test]
fn the_latency_is_held_to_a_sample() {
    let says = |n: usize| facts_hold(|| Late(vec![0.0; 7], 0, n), RATE);
    says(7).unwrap();
    says(8).unwrap();
    let wrong = says(9).unwrap_err();
    assert!(wrong.contains("7 samples late, and it says 9"), "{wrong}");
    // Said to be sooner, what's left after the sound is a tail.
    assert!(says(3).unwrap_err().contains("a tail of 4 samples"));
}

/// The same delay, saying it takes one channel or two.
struct Either(Late);

impl Stage for Either {
    type Settings = ();
    fn make(rate: f64) -> Either {
        Either(Late::make(rate))
    }
    fn set(&mut self, (): &()) {}
    fn settings(&self) {}
    fn process(&mut self, x: &mut [f64]) {
        self.0.process(x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.0.process2(l, r);
    }
    fn facts(&self) -> Facts {
        Facts { channels: Channels::Either, ..self.0.facts() }
    }
}

#[test]
fn a_channel_that_is_let_by_is_caught() {
    let said = facts_hold(|| Either::make(0.0), RATE).unwrap_err();
    assert!(said.contains("two alike"), "{said}");
}

/// A gain that goes by the sample's number, round every seven: told where it starts, or not listening.
struct Counts {
    n: u64,
    listens: bool,
}

impl Stage for Counts {
    type Settings = ();
    fn make(_: f64) -> Counts {
        Counts { n: 0, listens: true }
    }
    fn set(&mut self, (): &()) {}
    fn settings(&self) {}
    fn process(&mut self, x: &mut [f64]) {
        for v in x {
            *v *= (self.n % 7) as f64 / 7.0;
            self.n += 1;
        }
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.process(l);
        r.copy_from_slice(l);
    }
    fn facts(&self) -> Facts {
        Facts { mark: Mark::Off, ..Facts::THROUGH }
    }
    fn start_at(&mut self, n: u64) {
        if self.listens {
            self.n = n;
        }
    }
}

#[test]
fn a_part_is_told_where_it_starts() {
    // A second of 48,000 isn't a whole number of sevens.
    let one = |listens: bool| move || Counts { listens, ..Counts::make(RATE as f64) };
    facts_hold(one(true), RATE).unwrap();
    let e = facts_hold(one(false), RATE).unwrap_err();
    assert!(e.contains("a part begun 0 samples early"), "{e}");
}
