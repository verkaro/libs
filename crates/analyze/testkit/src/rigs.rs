//! The rigs: the checks every shaping unit passes, whatever it does (`specs/shared.md`, "The test
//! rigs every unit uses"). A unit's tests implement [`Unit`] for it and call them; each panics,
//! saying what it found, when the unit fails. Each has a `try_` beside it that gives back what it
//! found instead, for a report (`analyze-probe`, 2026-12-22).
//!
//! Moved here 2026-12-22 from `dsp-dynamics`' tests, where they were written for its three units
//! (2026-11-12), when `dsp-eq` had a copy of its own and `dsp-drive` took the file by its path
//! (assay's milestone 1).

use crate::measure::{spectrum, tone};
use crate::signal::{faded, noise, sine, torture};
use core_units::{db_to_gain as level, gain_to_db_floored as db};
use dsp_control::{Control, Kind, Size};

/// What a rig drives: any unit, one channel or two, with its reduction read after a block.
pub trait Unit {
    fn process(&mut self, x: &mut [f64]);
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]);
    /// The reduction at the last block's end, in dB: 0 for a unit that takes nothing away by level.
    fn gr_db(&self) -> f64;
}

/// What can go wrong with a unit, done on purpose: a check that passes on [`Broken`] isn't checking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// A sample 40 dB down put in, eight times a second at 48 kHz.
    Click,
    /// A gain that's 0.1% more in every other block it's handed.
    Zipper,
    /// Not a number, for anything as quiet as a tail dying away.
    Quiet,
    /// A thousandth of full scale added.
    Dc,
    /// A little of the cube, with nothing done about what folds.
    Folds,
}

/// A unit with a [`Fault`] after it.
pub struct Broken<U> {
    unit: U,
    fault: Fault,
    /// Samples so far, and blocks.
    at: (usize, usize),
}

impl<U: Unit> Broken<U> {
    pub fn new(unit: U, fault: Fault) -> Broken<U> {
        Broken { unit, fault, at: (0, 0) }
    }

    fn harm(&self, x: &mut [f64]) {
        for (k, v) in x.iter_mut().enumerate() {
            match self.fault {
                Fault::Click if (self.at.0 + k) % 6000 == 3000 => *v += 0.01,
                Fault::Zipper if self.at.1 % 2 == 1 => *v *= 1.001,
                Fault::Quiet if *v != 0.0 && v.abs() < 1e-14 => *v = f64::NAN,
                Fault::Dc => *v += 1e-3,
                Fault::Folds => *v += 0.02 * *v * *v * *v,
                _ => {}
            }
        }
    }
}

impl<U: Unit> Unit for Broken<U> {
    fn process(&mut self, x: &mut [f64]) {
        self.unit.process(x);
        self.harm(x);
        self.at = (self.at.0 + x.len(), self.at.1 + 1);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        self.unit.process2(l, r);
        self.harm(l);
        self.harm(r);
        self.at = (self.at.0 + l.len(), self.at.1 + 1);
    }
    fn gr_db(&self) -> f64 {
        self.unit.gr_db()
    }
}

/// One level of the stepped sine: its input in dBFS and where to read it.
#[derive(Clone, Copy, Debug)]
pub struct Step {
    pub db: f64,
    pub from: usize,
    pub len: usize,
}

/// 1 kHz from −60 to 0 dBFS in 1 dB steps, each held `hold` seconds (at least 0.1), one
/// continuous sine; each read over its last 100 ms.
pub fn stepped_sine(rate: u32, hold: f64) -> (Vec<f64>, Vec<Step>) {
    let len = rate as usize / 10;
    let (mut x, mut steps) = (Vec::new(), Vec::new());
    each_step(rate, hold, |d, step| {
        steps.push(Step { db: d, from: x.len() + step.len() - len, len });
        x.extend_from_slice(&step);
    });
    (x, steps)
}

/// The stepped sine a step at a time, for a long hold that needn't be held in memory: `f` is
/// handed each step's level and its samples, in order, the sine continuous across them.
pub fn each_step(rate: u32, hold: f64, mut f: impl FnMut(f64, Vec<f64>)) {
    let h = (hold * rate as f64) as usize;
    assert!(h >= rate as usize / 10);
    let w = core::f64::consts::TAU * 1000.0 / rate as f64;
    for i in 0..=60 {
        let d = -60.0 + i as f64;
        let a = level(d);
        f(d, (0..h).map(|k| a * libm::sin(w * (i * h + k) as f64)).collect());
    }
}

/// A step's output level in dBFS by its fundamental, over its last 100 ms.
pub fn read_tail(y: &[f64], rate: u32) -> f64 {
    let len = rate as usize / 10;
    db(tone(&y[y.len() - len..], 1000.0, rate, 0, len).0)
}

/// Each step's output level in dBFS, sine-referenced, by its fundamental.
pub fn read_steps(y: &[f64], rate: u32, steps: &[Step]) -> Vec<(f64, f64)> {
    steps.iter().map(|s| (s.db, db(tone(y, 1000.0, rate, s.from, s.len).0))).collect()
}

/// A constant `lo` until `up`, `hi` until `down`, then `lo`, `n` samples in all.
pub fn dc_step(n: usize, up: usize, down: usize, lo: f64, hi: f64) -> Vec<f64> {
    (0..n).map(|k| if k >= up && k < down { hi } else { lo }).collect()
}

/// 1 kHz at −30 dBFS, −6 from `up` to `down`, then −30 again: the RFCs' burst.
pub fn burst(rate: u32, n: usize, up: usize, down: usize) -> Vec<f64> {
    let w = core::f64::consts::TAU * 1000.0 / rate as f64;
    (0..n)
        .map(|k| {
            let a = if k >= up && k < down { level(-6.0) } else { level(-30.0) };
            a * libm::sin(w * k as f64)
        })
        .collect()
}

fn run<U: Unit>(u: &mut U, l: &mut [f64], r: Option<&mut [f64]>, block: usize) {
    match r {
        None => l.chunks_mut(block).for_each(|b| u.process(b)),
        Some(r) => {
            for (a, b) in l.chunks_mut(block).zip(r.chunks_mut(block)) {
                u.process2(a, b);
            }
        }
    }
}

/// Equal to the bit.
pub fn same(a: &[f64], b: &[f64]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
}

/// The same input through blocks of 1, 64 and 1,024, one channel and two, bit for bit equal; and
/// a run repeated on a fresh unit, bit for bit equal. `apply` is called before each block with
/// the block's first sample's position, so a unit can take settings at multiples of 1,024.
pub fn blocks<U: Unit>(make: impl Fn() -> U, apply: impl Fn(&mut U, usize), l: &[f64], r: &[f64]) {
    or_panic(try_blocks(make, apply, l, r));
}

/// A rig's fault, as a test wants it.
fn or_panic<T>(found: Result<T, String>) -> T {
    found.unwrap_or_else(|fault| panic!("{fault}"))
}

/// `fault` unless `ok`.
fn hold(ok: bool, fault: impl FnOnce() -> String) -> Result<(), String> {
    if ok { Ok(()) } else { Err(fault()) }
}

/// [`blocks`], its fault given back.
pub fn try_blocks<U: Unit>(
    make: impl Fn() -> U,
    apply: impl Fn(&mut U, usize),
    l: &[f64],
    r: &[f64],
) -> Result<(), String> {
    let go = |block: usize, two: bool| {
        let mut u = make();
        let (mut a, mut b) = (l.to_vec(), r.to_vec());
        let mut at = 0;
        while at < a.len() {
            let end = (at + block).min(a.len());
            apply(&mut u, at);
            if two {
                u.process2(&mut a[at..end], &mut b[at..end]);
            } else {
                u.process(&mut a[at..end]);
            }
            at = end;
        }
        (a, b)
    };
    for two in [false, true] {
        let first = go(1024, two);
        let again = go(1024, two);
        hold(same(&first.0, &again.0) && same(&first.1, &again.1), || format!("twice, two {two}"))?;
        for block in [1, 64] {
            let (a, b) = go(block, two);
            hold(same(&first.0, &a) && same(&first.1, &b), || format!("block {block}, two {two}"))?;
        }
    }
    Ok(())
}

/// What [`finite`] plays, each a name and a second of it: the torture set, silence, DC at ±1,
/// full-scale noise and a −300 dBFS tail.
pub fn trials(rate: u32) -> Vec<(&'static str, Vec<f64>)> {
    let n = rate as usize;
    let mut signals = torture(rate, 1.0);
    signals.push(("silence", vec![0.0; n]));
    signals.push(("DC +1", vec![1.0; n]));
    signals.push(("DC −1", vec![-1.0; n]));
    signals.push(("full-scale noise", noise(n, 1.0, 9)));
    signals.push(("−300 dBFS", noise(n, 1e-15, 4)));
    signals
}

/// The [`trials`], every output finite, one channel and two.
pub fn finite<U: Unit>(make: impl Fn() -> U, rate: u32) {
    or_panic(try_finite(make, rate));
}

/// [`finite`], its fault given back: the trial that came out not finite.
pub fn try_finite<U: Unit>(make: impl Fn() -> U, rate: u32) -> Result<(), String> {
    for (name, x) in trials(rate) {
        let mut y = x.clone();
        run(&mut make(), &mut y, None, 256);
        hold(y.iter().all(|v| v.is_finite()), || name.to_string())?;
        let (mut a, mut b) = (x.clone(), x.iter().map(|v| -0.5 * v).collect::<Vec<_>>());
        run(&mut make(), &mut a, Some(&mut b), 256);
        hold(a.iter().chain(&b).all(|v| v.is_finite()), || format!("{name}, two channels"))?;
    }
    Ok(())
}

/// A source in the left alone, the right alone, then both: one detector for both channels, so the
/// reduction is the same sample by sample in each run, the left-only run's left is the right-only
/// run's right, and the two-channel run's channels are equal.
pub fn linked<U: Unit>(make: impl Fn() -> U, x: &[f64]) {
    or_panic(try_linked(make, x));
}

/// [`linked`], its fault given back.
pub fn try_linked<U: Unit>(make: impl Fn() -> U, x: &[f64]) -> Result<(), String> {
    let n = x.len();
    let one_by_one = |l: &mut [f64], r: &mut [f64]| {
        let mut u = make();
        let mut gr = Vec::with_capacity(n);
        for k in 0..n {
            u.process2(&mut l[k..k + 1], &mut r[k..k + 1]);
            gr.push(u.gr_db());
        }
        gr
    };
    let (mut l1, mut r1) = (x.to_vec(), vec![0.0; n]);
    let g1 = one_by_one(&mut l1, &mut r1);
    let (mut l2, mut r2) = (vec![0.0; n], x.to_vec());
    let g2 = one_by_one(&mut l2, &mut r2);
    let (mut l3, mut r3) = (x.to_vec(), x.to_vec());
    let g3 = one_by_one(&mut l3, &mut r3);
    for (ok, what) in [
        (same(&g1, &g2), "left alone and right alone reduce alike"),
        (same(&l1, &r2), "left alone and right alone come out alike"),
        (same(&l3, &r3), "both channels alike"),
        (g1.iter().any(|&g| g > 0.0), "the source was reduced"),
        (g3.iter().zip(&g1).all(|(a, b)| a == b), "both: the same detector reading"),
    ] {
        hold(ok, || format!("not so: {what}"))?;
    }
    Ok(())
}

/// The largest sample-to-sample difference from `from` on.
pub fn largest_step(y: &[f64], from: usize) -> f64 {
    y[from..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f64::max)
}

/// The loudest bin above `above` Hz in 4,096-sample Hann windows hopping by 1,024, in dBFS.
pub fn loudest_above(y: &[f64], from: usize, rate: u32, above: f64) -> f64 {
    let n = 4096;
    let hann: Vec<f64> =
        (0..n).map(|k| 0.5 - 0.5 * libm::cos(core::f64::consts::TAU * k as f64 / n as f64)).collect();
    // Scaled so a sine's bin reads its peak: sine-referenced.
    let norm = n as f64 / hann.iter().sum::<f64>();
    let lo = libm::ceil(above * n as f64 / rate as f64) as usize;
    let mut worst = -300.0f64;
    let mut at = from;
    while at + n <= y.len() {
        let w: Vec<f64> = y[at..at + n].iter().zip(&hann).map(|(v, h)| v * h).collect();
        worst = spectrum(&w)[lo..].iter().map(|&m| db(m * norm)).fold(worst, f64::max);
        at += 1024;
    }
    worst
}

/// How long a held key's signal is at least: a quarter second, a second of changes, half a second.
pub fn held_key_len(rate: u32) -> usize {
    let r = rate as usize;
    r / 4 + (0.002 * rate as f64) as usize * 500 + r / 2
}

/// What a held key gave ([`held_key_on`]).
#[derive(Clone, Debug)]
pub struct Held {
    /// The output, as long as the signal.
    pub out: Vec<f64>,
    /// The largest sample-to-sample difference, and the most allowed.
    pub step: f64,
    pub bound: f64,
    /// The first sample further from the one before it than that.
    pub at: Option<usize>,
    /// The loudest bin above `above` Hz, in dBFS, and the line it has to be under.
    pub burst: f64,
    pub line: f64,
    pub above: f64,
}

impl Held {
    /// Whether it held: the fault in words if there was a step, or a burst.
    pub fn check(&self) -> Result<(), String> {
        let Held { step, bound, at, burst, line, above, .. } = self;
        hold(step <= bound, || {
            format!("a step of {step:e} against {bound:e}, the first at sample {}", at.unwrap_or(0))
        })?;
        hold(burst < line, || format!("{burst:.1} dB above {above} Hz, the line {line:.1}"))
    }
}

/// The held key's tone. Not 1 kHz: a setting changes every 2 ms, which is two whole cycles of 1 kHz
/// at 48 and 96 kHz, so every change fell on a zero crossing, where a gain that jumps clicks least,
/// and a unit that jumped by 1 dB passed (found 2026-12-22 by the rigs' own tests, and moved the
/// same day).
pub const HELD_HZ: f64 = 997.0;

/// `specs/shared.md`'s held key: a sine of [`HELD_HZ`] at −12 dBFS, faded in, `set` with each value of
/// `path` in turn every 2 ms for a second, after a quarter second at its start. No step larger
/// than 1.1× the largest through the unit held at either end of the path, and nothing above 4 kHz
/// louder than −80 dBFS, or 3 dB over the louder end held still where that's over −80 (Warren,
/// 2026-11-12: the FET's stage reads −60 at Input +40 with nothing moving; the line is for clicks,
/// not colour). `after` is handed the unit 50 ms after the last setting, for the unit's own check
/// that the last setting holds.
pub fn held_key<U: Unit>(
    make: impl Fn() -> U,
    set: impl Fn(&mut U, f64),
    after: impl Fn(&U, f64),
    rate: u32,
    path: &[f64],
    what: &str,
) {
    held_key_between(make, set, after, rate, path, &[], what);
}

/// [`held_key`], bounded by the unit held at each of `between` as well as at the ends: for a control
/// that steps most, and is brightest, in the middle of its range with nothing moving (Drive's hard
/// clip near 22 dB, its fold near 24; Warren, 2026-12-19). The burst's line is then the loudest of
/// them held still, with no 3 dB over it.
pub fn held_key_between<U: Unit>(
    make: impl Fn() -> U,
    set: impl Fn(&mut U, f64),
    after: impl Fn(&U, f64),
    rate: u32,
    path: &[f64],
    between: &[f64],
    what: &str,
) {
    let x = faded(sine(HELD_HZ, level(-12.0), held_key_len(rate), rate), rate as usize / 50);
    held_or_panic(try_held_key(&x, 4000.0, make, set, after, rate, path, between), rate, what);
}

fn held_or_panic(h: Held, rate: u32, what: &str) -> Held {
    eprintln!(
        "held key {what} at {rate}: a step of {:.4} of the most allowed; {:.1} dB above {} Hz, the line {:.1}",
        h.step / h.bound,
        h.burst,
        h.above,
        h.line
    );
    or_panic(h.check().map_err(|fault| format!("{what} at {rate}: {fault}")));
    h
}

/// The held key on a signal of the unit's own ([`held_key_len`] long, or longer for a unit's own
/// check of what comes after), the burst checked above `above` Hz. A switch's path (eight distinct
/// values or fewer) bounds the steps by every position held, not its ends alone: the loudest may be
/// in the middle (the de-esser's Listen band, the optical's 2:1).
#[allow(clippy::too_many_arguments)]
pub fn held_key_on<U: Unit>(
    x: &[f64],
    above: f64,
    make: impl Fn() -> U,
    set: impl Fn(&mut U, f64),
    after: impl Fn(&U, f64),
    rate: u32,
    path: &[f64],
    what: &str,
) -> Held {
    held_or_panic(try_held_key(x, above, make, set, after, rate, path, &[]), rate, what)
}

/// The held key's measuring, for a report: nothing asserted but by `after`, and [`Held::check`] says
/// whether it held. `between` is [`held_key_between`]'s, empty for none.
#[allow(clippy::too_many_arguments)]
pub fn try_held_key<U: Unit>(
    x: &[f64],
    above: f64,
    make: impl Fn() -> U,
    set: impl Fn(&mut U, f64),
    after: impl Fn(&U, f64),
    rate: u32,
    path: &[f64],
    between: &[f64],
) -> Held {
    let r = rate as usize;
    let (pre, hop, changes) = (r / 4, (0.002 * rate as f64) as usize, 500);
    assert!(x.len() >= held_key_len(rate), "too short for a held key");
    let x = x.to_vec();
    let held = |v: f64| {
        let mut u = make();
        set(&mut u, v);
        let mut y = x.clone();
        run(&mut u, &mut y, None, 1024);
        y
    };
    let mut u = make();
    set(&mut u, path[0]);
    let mut y = x.clone();
    u.process(&mut y[..pre]);
    let mut last = path[0];
    for i in 0..changes {
        last = path[i % path.len()];
        set(&mut u, last);
        let at = pre + i * hop;
        u.process(&mut y[at..at + hop]);
    }
    let end = pre + changes * hop;
    let then = end + (0.05 * rate as f64) as usize;
    u.process(&mut y[end..then]);
    after(&u, last);
    u.process(&mut y[then..]);

    let from = r / 10;
    let lo = path.iter().cloned().fold(f64::MAX, f64::min);
    let hi = path.iter().cloned().fold(f64::MIN, f64::max);
    let mut distinct = path.to_vec();
    distinct.sort_by(f64::total_cmp);
    distinct.dedup();
    let ends = if distinct.len() <= 8 { distinct } else { vec![lo, hi] };
    let (mut bound, mut base) = (0.0f64, -300.0f64);
    for &v in &ends {
        let h = held(v);
        bound = bound.max(1.1 * largest_step(&h, from));
        base = base.max(loudest_above(&h, from, rate, above));
    }
    for &v in between {
        let h = held(v);
        bound = bound.max(1.1 * largest_step(&h, from));
        base = base.max(loudest_above(&h, from, rate, above));
    }
    let step = largest_step(&y, from);
    let at = (from + 1..y.len()).find(|&k| (y[k] - y[k - 1]).abs() > bound);
    let burst = loudest_above(&y, from, rate, above);
    let room = if between.is_empty() { 3.0 } else { 0.0 };
    let line = if base < -80.0 { -80.0 } else { base + room };
    Held { out: y, step, bound, at, burst, line, above }
}

/// A control's grid by fine steps, its low end to its high end and back: a held key's path.
pub fn grid(list: &[Control], id: &str) -> Vec<f64> {
    let c = dsp_control::find(list, id).unwrap();
    let Kind::Value { lo, hi, .. } = c.kind else { panic!("{id} is a switch") };
    let mut up = vec![lo];
    while *up.last().unwrap() < hi {
        up.push(c.step(*up.last().unwrap(), 1, Size::Fine));
    }
    let down: Vec<f64> = up.iter().rev().skip(1).cloned().collect();
    up.extend(down);
    up
}

/// `specs/shared.md`, "Denormals": `lead` (a second of signal), then ten seconds of silence, two
/// channels, timed a block of 1,024 at a time: a block at the end takes no longer than one at the
/// start (within 2×, by medians).
pub fn tail<U: Unit>(u: &mut U, lead: &[f64], rate: u32) {
    let (start, end) = time_tail(u, lead, rate);
    eprintln!("a block: {start} ns at the start, {end} ns at the end");
    assert!(end < 2 * start.max(1), "{end} ns against {start}");
}

/// [`tail`]'s measuring: what a block takes at the start and at the end, in ns, by medians.
pub fn time_tail<U: Unit>(u: &mut U, lead: &[f64], rate: u32) -> (u128, u128) {
    use std::time::Instant;
    let blocks = (lead.len() + 10 * rate as usize) / 1024;
    let mut times = vec![];
    for k in 0..blocks {
        let mut l = [0.0; 1024];
        if let Some(b) = lead.get(k * 1024..(k + 1) * 1024) {
            l.copy_from_slice(b);
        }
        let mut r = l;
        let t = Instant::now();
        u.process2(&mut l, &mut r);
        times.push(t.elapsed().as_nanos());
    }
    let median = |t: &[u128]| {
        let mut t = t.to_vec();
        t.sort();
        t[t.len() / 2]
    };
    (median(&times[..40]), median(&times[times.len() - 90..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    /// A gain that moves at once when it's set, so a held key clicks; and, asked to, does what each
    /// rig is there to catch.
    #[derive(Clone, Copy, Default)]
    struct Plain {
        gain: f64,
        /// Ramps the gain over a block, whatever its length.
        by_block: bool,
        /// Not a number on a block quieter than −290 dBFS and not silent.
        nan_when_quiet: bool,
    }

    impl Unit for Plain {
        fn process(&mut self, x: &mut [f64]) {
            let n = x.len() as f64;
            let peak = crate::measure::peak(x);
            let quiet = peak > 0.0 && peak < level(-290.0);
            for (k, v) in x.iter_mut().enumerate() {
                let g = if self.by_block { self.gain * k as f64 / n } else { self.gain };
                *v = if quiet && self.nan_when_quiet { f64::NAN } else { *v * g };
            }
        }
        fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
            self.process(l);
            self.process(r);
        }
        fn gr_db(&self) -> f64 {
            0.0
        }
    }

    fn half() -> Plain {
        Plain { gain: 0.5, ..Plain::default() }
    }

    fn held(path: &[f64]) {
        held_key(half, |u, v| u.gain = v, |u, v| assert_eq!(u.gain, v), RATE, path, "gain");
    }

    #[test]
    fn the_stepped_sine_reads_a_plain_gain() {
        for rate in [44_100, 48_000, 96_000] {
            let (x, steps) = stepped_sine(rate, 0.2);
            let mut y = x.clone();
            Plain { gain: level(-6.0), ..half() }.process(&mut y);
            for (i, o) in read_steps(&y, rate, &steps) {
                assert!((o - i + 6.0).abs() < 0.001, "{rate} at {i}: {o}");
            }
        }
    }

    #[test]
    fn a_plain_gain_passes() {
        let x = noise(4096, 0.5, 1);
        blocks(half, |_, _| {}, &x, &x);
        finite(half, RATE);
        held(&[0.5]);
    }

    #[test]
    #[should_panic(expected = "block 1, two false")]
    fn a_unit_that_hears_its_blocks_is_caught() {
        let x = noise(4096, 0.5, 1);
        blocks(|| Plain { by_block: true, ..half() }, |_, _| {}, &x, &x);
    }

    #[test]
    #[should_panic(expected = "−300 dBFS")]
    fn a_unit_that_loses_a_quiet_tail_is_caught() {
        finite(|| Plain { nan_when_quiet: true, ..half() }, RATE);
    }

    #[test]
    #[should_panic(expected = "a step of")]
    fn a_unit_that_steps_is_caught() {
        held(&[0.1, 1.0]);
    }

    /// 0.5 dB at a time, at every rate: what a tone on the 2 ms grid let by at 48 and 96 kHz.
    #[test]
    fn small_steps_are_caught_at_every_rate() {
        let x = |rate| faded(sine(HELD_HZ, level(-12.0), held_key_len(rate), rate), rate as usize / 50);
        for rate in [44_100, 48_000, 96_000] {
            let path = [level(-0.5), 1.0];
            let h = try_held_key(&x(rate), 4000.0, half, |u, v| u.gain = v, |_, _| {}, rate, &path, &[]);
            assert!(h.check().is_err(), "{rate}: {:e} of {:e}, {:.1} dB", h.step, h.bound, h.burst);
        }
    }

    /// Steps too small for the step check, heard above 4 kHz.
    #[test]
    #[should_panic(expected = "dB above 4000 Hz")]
    fn a_unit_that_zips_is_caught() {
        held(&(0..=48).map(|i| level(-0.5 * (i - 24i32).abs() as f64)).collect::<Vec<_>>());
    }
}
