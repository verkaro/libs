//! What both units' tests run them with.

use analyze_testkit::corpus::speech;
use analyze_testkit::measure::response;
use analyze_testkit::rigs;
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

/// A unit read by assay's engine: `checks`, in its TOML, at `rate`. Panics with what didn't pass.
pub fn measured<U: rigs::Unit>(rate: u32, name: &str, checks: &str, make: impl Fn() -> U) {
    let text = format!("schema = 1\nname = \"{name}\"\nrate = {rate}\n{checks}");
    let report = analyze_probe::run(&analyze_probe::Plan::from_toml(&text).unwrap(), make);
    report.outcomes.iter().for_each(|o| println!("{name} at {rate}: {}", o.line()));
    report.must_pass();
}

/// Where a sweep has got to, by its lowest notch: `u` given a click every 10 ms, and each one's answer looked
/// over from `lo` Hz up for the first frequency that's 20 dB down. Hz, a hundred readings a second. The
/// answer has to be over in 5 ms or so, and the sweep slow beside that.
pub fn lowest_notch(u: &mut impl Stage, rate: u32, secs: usize, lo: f64) -> Vec<f64> {
    let hop = rate as usize / 100;
    let mut x = vec![0.0; hop * 100 * secs];
    x.iter_mut().step_by(hop).for_each(|v| *v = 1.0);
    u.process(&mut x);
    let gain = |h: &[f64], hz: f64| response(h, hz, rate).gain;
    x.chunks(hop)
        .map(|h| {
            let end = h.iter().rposition(|v| v.abs() > 1e-6).map_or(0, |k| k + 1);
            let h = &h[..end];
            let step = 1.02;
            let mut hz = lo;
            let mut near = [gain(h, hz / step), gain(h, hz), gain(h, hz * step)];
            while !(near[1] < 0.1 && near[1] <= near[0] && near[1] <= near[2]) {
                hz *= step;
                assert!(hz < 0.45 * f64::from(rate), "no notch");
                near = [near[1], near[2], gain(h, hz * step)];
            }
            deepest(|hz| gain(h, hz), hz / step, hz * step)
        })
        .collect()
}

/// Where `gain` is least between `lo` and `hi`, with one dip there.
pub fn deepest(gain: impl Fn(f64) -> f64, mut lo: f64, mut hi: f64) -> f64 {
    for _ in 0..60 {
        let (a, b) = (lo + (hi - lo) / 3.0, hi - (hi - lo) / 3.0);
        if gain(a) < gain(b) { hi = b } else { lo = a }
    }
    0.5 * (lo + hi)
}

/// The least and the most of `x`.
pub fn ends(x: &[f64]) -> (f64, f64) {
    x.iter().fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
}

/// What every unit passes (`specs/shared.md`, "The test rigs every unit uses", and the brief's section 7), as
/// tests of `$unit` in its own module: in each of `$ways`, its settings. `$slow` are the controls that take half a
/// second, `$wave` the one that leaves its wave somewhere else, and `$between` where a held key on a control is
/// bounded besides its ends, and `$apart` how far from where it would have started a moved control may end: 0, but
/// for what goes round, whose rounding has a past.
macro_rules! rules {
    ($unit:ident, $ways:expr, slow: $slow:expr, wave: $wave:expr, between: $between:expr, apart: $apart:expr) => {
        impl analyze_testkit::rigs::Unit for $unit {
            fn process(&mut self, x: &mut [f64]) {
                $unit::process(self, x);
            }
            fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
                $unit::process2(self, l, r);
            }
            fn gr_db(&self) -> f64 {
                self.readouts().gr_db
            }
        }

        mod rules {
            use super::*;
            use crate::testing::{RATES, Untold, run, through, unit, voice};
            use analyze_testkit::rigs::{self, same};
            use analyze_testkit::signal::noise;
            use dsp_control::{Kind, Memory};

            fn ways() -> Vec<Settings> {
                $ways
            }

            #[test]
            fn the_controls_are_sound() {
                dsp_control::check(controls()).unwrap();
                assert_eq!(dsp_control::check_names("it", controls()).unwrap(), [""; 0]);
                let mut s = Settings::default();
                for c in controls() {
                    assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
                    let (lo, hi) = match c.kind {
                        Kind::Switch { positions, .. } => (0.0, (positions.len() - 1) as f64),
                        Kind::Value { lo, hi, .. } => (lo, hi),
                    };
                    for (v, held) in [(lo, lo), (hi, hi), (lo - 1.0, lo), (hi + 1.0, hi)] {
                        assert!(s.set_by_id(c.id, v), "{}", c.id);
                        assert_eq!(s.get(c.id), Some(held), "{}", c.id);
                    }
                }
                assert!(!s.set_by_id("tone", 1.0) && s.get("tone").is_none());
            }

            #[test]
            fn out_is_the_input_to_the_bit() {
                let (l, r) = (voice(48_000, 0.5), noise(24_000, 0.5, 2));
                for s in ways() {
                    let mut u = unit::<$unit>(48_000, &Settings { on: false, ..s });
                    assert_eq!(u.facts(), Facts::THROUGH);
                    let [a, b] = run(&mut u, &l, &r);
                    assert!(same(&l, &a) && same(&r, &b), "{s:?}");
                }
            }

            #[test]
            fn nothing_in_is_nothing_out() {
                for s in ways() {
                    // One that rings is 0 once it's under 1e-200, so many times its tail: the longest of them,
                    // minutes, are left to their facts, below.
                    let rest = 24_000.max(unit::<$unit>(48_000, &s).facts().tail * 75);
                    if rest > 4_000_000 {
                        continue;
                    }
                    let mut x = vec![0.0; 24_000 + rest];
                    assert!(through::<$unit>(48_000, &s, &x).iter().flatten().all(|v| *v == 0.0), "{s:?}");
                    x[..4_800].copy_from_slice(&noise(4_800, 1.0, 3));
                    let y = through::<$unit>(48_000, &s, &x);
                    assert!(y.iter().all(|y| y[rest..].iter().all(|v| *v == 0.0)), "after a sound, {s:?}");
                }
            }

            #[test]
            fn its_facts_hold() {
                std::thread::scope(|scope| {
                    for rate in RATES {
                        scope.spawn(move || {
                            for s in ways() {
                                analyze_probe::facts_hold(|| unit::<$unit>(rate, &s), rate)
                                    .unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
                            }
                        });
                    }
                });
                let untold = || Untold(unit::<$unit>(48_000, &Settings::default()));
                let found = analyze_probe::facts_hold(untold, 48_000).unwrap_err();
                assert!(found.starts_with("a part begun"), "{found}");
            }

            #[test]
            fn the_seed_is_where_it_starts() {
                let x = voice(48_000, 0.5);
                let by = |seed| {
                    let mut u = $unit::new(48_000.0);
                    u.seed(seed);
                    run(&mut u, &x, &x)[0].clone()
                };
                assert!(same(&by(1), &by(1)) && !same(&by(1), &by(2)));
                assert!(same(&by(0), &through::<$unit>(48_000, &Settings::default(), &x)[0]));
            }

            #[test]
            fn one_channel_is_the_left_and_each_is_its_own() {
                let (l, r) = (voice(48_000, 0.5), noise(24_000, 0.5, 2));
                for s in ways() {
                    let mut one = l.clone();
                    unit::<$unit>(48_000, &s).process(&mut one);
                    let both = run(&mut unit::<$unit>(48_000, &s), &l, &r);
                    assert!(same(&one, &both[0]), "{s:?}");
                    assert!(same(&both[1], &through::<$unit>(48_000, &s, &r)[1]), "{s:?}");
                }
            }

            #[test]
            fn the_same_bits_at_any_block_size() {
                for rate in RATES {
                    let (l, r) = (voice(rate, 1.0), noise(rate as usize, 0.8, 2));
                    let ways = ways();
                    let apply = |u: &mut $unit, at: usize| {
                        if at.is_multiple_of(1024) {
                            let i = at / 1024;
                            u.set(&Settings { on: i % 7 != 3, ..ways[i / 2 % ways.len()] });
                        }
                    };
                    rigs::blocks(|| $unit::new(f64::from(rate)), apply, &l, &r);
                }
            }

            #[test]
            fn every_output_is_finite() {
                for rate in RATES {
                    ways().iter().for_each(|s| rigs::finite(|| unit::<$unit>(rate, s), rate));
                }
            }

            #[test]
            fn a_tail_to_silence_takes_no_longer() {
                rigs::tail(&mut $unit::new(48_000.0), &voice(48_000, 1.0), 48_000);
            }

            #[test]
            fn a_held_key_glides() {
                let held = |rate: u32, id: &str, path: &[f64]| {
                    let put = |u: &mut $unit, v: f64| {
                        let mut s = u.settings();
                        assert!(s.set_by_id(id, v));
                        u.set(&s);
                    };
                    let after = |u: &$unit, last: f64| {
                        assert_eq!(u.settings().get(id), Some(last));
                        assert!(u.settled() || $slow.contains(&id), "{id}");
                    };
                    let between: fn(&str) -> &'static [f64] = $between;
                    rigs::held_key_between(
                        || $unit::new(f64::from(rate)),
                        put,
                        after,
                        rate,
                        path,
                        between(id),
                        id,
                    );
                };
                std::thread::scope(|scope| {
                    for rate in RATES {
                        scope.spawn(move || {
                            for c in controls() {
                                let path = match c.kind {
                                    Kind::Switch { positions, .. } => {
                                        (0..positions.len()).map(|k| k as f64).collect()
                                    }
                                    Kind::Value { .. } => rigs::grid(controls(), c.id),
                                };
                                held(rate, c.id, &path);
                            }
                        });
                    }
                });
            }

            /// But for the one that leaves the wave somewhere else.
            #[test]
            fn a_moved_control_ends_where_it_would_have_started() {
                let at = 12_000;
                for c in controls().iter().filter(|c| c.id != $wave) {
                    let mut s = Settings::default();
                    let most = match c.kind {
                        Kind::Switch { positions, .. } => (positions.len() - 1) as f64,
                        Kind::Value { hi, .. } => hi,
                    };
                    assert!(s.set_by_id(c.id, if most == c.default { 0.0 } else { most }));
                    let past = match unit::<$unit>(48_000, &s).facts().memory {
                        Memory::Short(n) => 2 * n,
                        _ => 0,
                    };
                    let from = 26_000 + past;
                    let x = noise(at + from + 34_000, 0.5, 8);
                    let want = through::<$unit>(48_000, &s, &x);
                    let mut u = $unit::new(48_000.0);
                    run(&mut u, &x[..at], &x[..at]);
                    u.set(&s);
                    assert!(!u.settled(), "{}", c.id);
                    let got = run(&mut u, &x[at..], &x[at..]);
                    assert!(u.settled(), "{}", c.id);
                    for (got, want) in got.iter().zip(&want) {
                        let apart = got[from..].iter().zip(&want[at + from..]);
                        let apart = apart.fold(0.0f64, |m, (a, b)| m.max((a - b).abs()));
                        assert!(apart <= $apart, "{}: {apart:e}", c.id);
                    }
                }
            }
        }
    };
}
pub(crate) use rules;
