//! The ensemble's checks (`BRIEF-futz-modulation.md`, section 7), by hand until assay runs them (step M7).

use super::*;
use crate::parts;
use crate::testing::{RATES, Untold, chord, run, through, unit, voice};
use analyze_testkit::db;
use analyze_testkit::measure::{null, peak, rms};
use analyze_testkit::rigs::{self, grid, same};
use analyze_testkit::signal::{noise, sine};

impl rigs::Unit for Ensemble {
    fn process(&mut self, x: &mut [f64]) {
        Ensemble::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Ensemble::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        self.readouts().gr_db
    }
}

const LINE: [Line; 2] = [Line::Clean, Line::Bucket];

fn with(line: Line) -> Settings {
    Settings { line, ..Settings::default() }
}

fn every_way() -> Vec<Settings> {
    let both = |s: Settings| LINE.map(|line| Settings { line, ..s });
    let d = Settings::default();
    [d, Settings { depth: 2.0, ..d }, Settings { depth: 0.0, mix: 40.0, ..d }, Settings { mix: 0.0, ..d }]
        .into_iter()
        .flat_map(both)
        .collect()
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("ensemble", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    assert_eq!(s, Settings { on: true, depth: 1.0, line: Line::Clean, mix: 100.0 });
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        assert!(s.set_by_id(c.id, c.default));
    }
    assert!(!s.set_by_id("rate", 1.0) && s.get("rate").is_none());
    assert!(s.set_by_id("line", 1.0) && s.line == Line::Bucket && s.get("line") == Some(1.0));
    let read = |id: &str, t: &str| dsp_control::find(controls(), id).unwrap().read(id, t);
    assert_eq!((read("line", "bucket"), read("depth", "1.5")), (Ok(1.0), Ok(1.5)));
    let t = Settings { depth: 9.0, mix: f64::NAN, ..s }.held();
    assert_eq!((t.depth, t.mix), (2.0, 100.0));
}

/// At its defaults it gives what solana's parts give, handed the unit's places (Warren, 2026-12-24): the
/// lines clean, and the bucket brigades on those lines' delays.
#[test]
fn at_its_defaults_its_solanas_parts_to_the_bit() {
    for rate in RATES {
        let x = voice(rate, 3.0);
        let hz = f64::from(rate);
        for seed in [0, 7] {
            let made = LINE.map(|line| {
                let mut u = unit::<Ensemble>(rate, &with(line));
                u.seed(seed);
                run(&mut u, &x, &x)
            });
            // solana's own draws for where they start.
            let mut slow = Lfo::new(0.6, core_rng::draw(seed, 12, 0, 0), hz);
            let mut fast = Lfo::new(5.63, core_rng::draw(seed, 13, 0, 0), hz);
            let mut lines = parts::ensemble::Ensemble::new(hz, 1.0, 0.0, 0.0);
            let mut bbd = parts::bbd::Bbd::new(hz);
            for (n, &x) in x.iter().enumerate() {
                let clean = lines.next_at(x, slow.advance().place, fast.advance().place);
                let bucket = bbd.next(x, lines.delays());
                for (made, (l, r)) in made.iter().zip([clean, bucket]) {
                    assert!(same(&[made[0][n], made[1][n]], &[l, r]), "{rate}, seed {seed}, {n}");
                }
            }
        }
    }
}

#[test]
fn out_and_no_mix_are_the_input_to_the_bit() {
    let (x, other) = (voice(48_000, 1.0), noise(48_000, 0.5, 2));
    for line in LINE {
        let [l, r] =
            run(&mut unit(48_000, &Settings { on: false, ..with(line) }) as &mut Ensemble, &x, &other);
        assert!(same(&x, &l) && same(&other, &r), "out, each side is its own");
        let [l, r] = through::<Ensemble>(48_000, &Settings { mix: 0.0, ..with(line) }, &x);
        assert!(same(&x, &l) && same(&x, &r));
    }
}

#[test]
fn nothing_in_is_nothing_out() {
    for s in every_way() {
        let mut x = vec![0.0; 144_000];
        assert!(through::<Ensemble>(48_000, &s, &x).iter().flatten().all(|v| *v == 0.0), "{s:?}");
        x[..4_800].copy_from_slice(&noise(4_800, 1.0, 3));
        let y = through::<Ensemble>(48_000, &s, &x);
        assert!(y.iter().all(|y| y[96_000..].iter().all(|v| *v == 0.0)), "after a sound, {s:?}");
    }
}

/// solana's `the_ensemble_is_wide_and_no_louder`, and its bucket brigades as loud as its lines.
#[test]
fn it_is_wide_and_no_louder() {
    for rate in RATES {
        let x = chord(rate, 10);
        let from = rate as usize;
        let was = rms(&x[from..]);
        let levels = LINE.map(|line| {
            let [l, r] = through::<Ensemble>(rate, &with(line), &x);
            let apart: Vec<f64> = l.iter().zip(&r).map(|(a, b)| a - b).collect();
            let by = [&l, &r].map(|y| db(rms(&y[from..]) / was));
            println!("{rate}, {line:?}: {by:+.2?} dB, apart {:.2}", rms(&apart[from..]) / was);
            assert!(rms(&apart[from..]) > 0.2 * was, "{rate}, {line:?}: not wide");
            assert!(by.iter().all(|b| b.abs() < 1.5), "{rate}, {line:?}: {by:?}");
            by[0].max(by[1])
        });
        assert!((levels[0] - levels[1]).abs() < 0.5, "{rate}: {levels:?}");
    }
}

#[test]
fn its_facts_hold() {
    let f = unit::<Ensemble>(48_000, &Settings::default()).facts();
    assert_eq!((f.channels, f.latency, f.mark), (Channels::OneToTwo, 0, Mark::Off));
    let out = Settings { on: false, ..Settings::default() };
    assert_eq!(unit::<Ensemble>(48_000, &out).facts(), Facts::THROUGH);
    for rate in RATES {
        for s in every_way() {
            analyze_probe::facts_hold(|| unit::<Ensemble>(rate, &s), rate)
                .unwrap_or_else(|e| panic!("{rate}: {e}: {s:?}"));
        }
    }
    let untold = || Untold(unit::<Ensemble>(48_000, &Settings::default()));
    let found = analyze_probe::facts_hold(untold, 48_000).unwrap_err();
    assert!(found.starts_with("a part begun"), "{found}");
}

/// Why the bucket brigades have no figure for their memory (2026-12-24; the brief had them as `Short`): a
/// part begun a second early, told where it is, still has its clocks somewhere else in their ticks. Clean,
/// the same part is the whole's.
#[test]
fn the_buckets_clocks_are_not_the_sample_numbers() {
    let rate = 48_000;
    let n = rate as usize;
    let x = voice(rate, 4.0);
    let off = LINE.map(|line| {
        let whole = through::<Ensemble>(rate, &with(line), &x);
        let mut u = unit::<Ensemble>(rate, &with(line));
        u.start_at(n as u64);
        let part = run(&mut u, &x[n..], &x[n..]);
        db(null(&part[0][n..], &whole[0][2 * n..]) / peak(&whole[0]))
    });
    println!(
        "a part begun a second early, against the whole: clean {:.0} dB, bucket {:.0} dB",
        off[0], off[1]
    );
    assert!(off[0] < -150.0 && off[1] > -100.0, "{off:?}");
}

#[test]
fn the_seed_is_where_it_starts() {
    let x = voice(48_000, 0.5);
    let by = |seed| {
        let mut u = Ensemble::new(48_000.0);
        u.seed(seed);
        run(&mut u, &x, &x)[0].clone()
    };
    assert!(same(&by(1), &by(1)) && !same(&by(1), &by(2)));
    assert!(same(&by(0), &through::<Ensemble>(48_000, &Settings::default(), &x)[0]));
}

/// The left is what's heard, and one channel is the left of what comes out.
#[test]
fn one_goes_in() {
    let (x, other) = (voice(48_000, 1.0), noise(48_000, 0.5, 2));
    for s in every_way() {
        let [l, r] = through::<Ensemble>(48_000, &s, &x);
        let [a, b] = run(&mut unit::<Ensemble>(48_000, &s), &x, &other);
        assert!(same(&l, &a) && same(&r, &b));
        let mut one = x.clone();
        unit::<Ensemble>(48_000, &s).process(&mut one);
        assert!(same(&one, &l));
    }
}

#[test]
fn the_same_bits_at_any_block_size() {
    for rate in RATES {
        let (l, r) = (voice(rate, 1.0), noise(rate as usize, 0.8, 2));
        let ways = every_way();
        let apply = |u: &mut Ensemble, at: usize| {
            if at.is_multiple_of(1024) {
                let i = at / 1024;
                u.set(&Settings { on: i % 7 != 3, ..ways[i / 2 % ways.len()] });
            }
        };
        rigs::blocks(|| Ensemble::new(f64::from(rate)), apply, &l, &r);
    }
}

#[test]
fn every_output_is_finite() {
    for rate in RATES {
        for line in LINE {
            rigs::finite(|| unit::<Ensemble>(rate, &Settings { depth: 2.0, mix: 60.0, ..with(line) }), rate);
        }
    }
}

#[test]
fn a_tail_to_silence_takes_no_longer() {
    rigs::tail(&mut unit::<Ensemble>(48_000, &with(Line::Bucket)), &voice(48_000, 1.0), 48_000);
}

#[test]
fn a_held_key_glides() {
    let held = |rate: u32, line: Line, id: &str, path: &[f64]| {
        let put = |u: &mut Ensemble, v: f64| {
            let mut s = u.settings();
            assert!(s.set_by_id(id, v));
            u.set(&s);
        };
        let after = |u: &Ensemble, last: f64| {
            assert_eq!(u.settings().get(id), Some(last));
            assert!(u.settled() || id == "depth", "{id}");
        };
        // Half and half is louder than either where the sound and the lines fall in step.
        let between: &[f64] = if id == "mix" { &[50.0] } else { &[] };
        rigs::held_key_between(|| unit::<Ensemble>(rate, &with(line)), put, after, rate, path, between, id);
    };
    std::thread::scope(|scope| {
        for rate in RATES {
            scope.spawn(move || {
                for line in LINE {
                    for id in ["in", "line"] {
                        held(rate, line, id, &[0.0, 1.0]);
                    }
                    for id in ["depth", "mix"] {
                        held(rate, line, id, &grid(controls(), id));
                    }
                }
            });
        }
    });
}

/// A control moved while it sounds ends where it would have been all along. Not the depth with the bucket
/// brigades, whose clocks have then counted something else.
#[test]
fn a_moved_control_ends_where_it_would_have_started() {
    let (rate, at) = (48_000, 12_000);
    let x = noise(2 * rate as usize, 0.5, 8);
    for (from, id, v) in [
        (Line::Clean, "depth", 1.7),
        (Line::Clean, "line", 1.0),
        (Line::Bucket, "line", 0.0),
        (Line::Clean, "mix", 30.0),
        (Line::Bucket, "in", 0.0),
    ] {
        let mut s = with(from);
        assert!(s.set_by_id(id, v));
        let want = through::<Ensemble>(rate, &s, &x);
        let mut u = unit::<Ensemble>(rate, &with(from));
        run(&mut u, &x[..at], &x[..at]);
        u.set(&s);
        assert!(!u.settled());
        let got = run(&mut u, &x[at..], &x[at..]);
        assert!(u.settled());
        for (got, want) in got.iter().zip(&want) {
            assert!(same(&got[26_000..], &want[at + 26_000..]), "{from:?}, {id}");
        }
    }
}

#[test]
fn it_reads_out_what_it_does() {
    let mut u = Ensemble::new(48_000.0);
    let mut l = sine(997.0, 0.5, 1024, 48_000);
    let mut r = l.clone();
    u.process2(&mut l, &mut r);
    let o = u.readouts();
    assert!((o.in_peak_db + 6.02).abs() < 0.01 && o.gr_db == 0.0);
    assert_eq!(o.out_peak_db, db(peak(&l).max(peak(&r))));
    assert!((o.delay_ms.iter().sum::<f64>() - 30.0).abs() < 1e-9, "{:?}", o.delay_ms);
    let want = start(0, SLOW_START) + 1023.0 * 0.6 / 48_000.0;
    assert!((o.phase - want.fract()).abs() < 1e-12, "{}", o.phase);
}
