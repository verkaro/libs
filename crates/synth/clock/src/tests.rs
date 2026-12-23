use core_rng::{between, draw};
use dsp_control::{check, find};

use crate::{Dir, Divide, Edge, Edges, HIGH, LOW, Pulse, STAGES, Stepper, divide, pulse, stepper};

const RATE: f64 = 96_000.0;

/// Seconds as what a pulse takes.
fn secs(s: f64) -> f64 {
    libm::log2(s)
}

#[test]
fn an_edge_is_where_the_line_between_two_samples_crosses_its_mark() {
    // A triangle, 0 to 1 and back, whose crossings can be written down, at periods that aren't whole.
    for period in [7.3, 100.0, 4_801.7] {
        let mut e = Edge::default();
        let (mut rose, mut fell) = (vec![], vec![]);
        for n in 1..=200_000u32 {
            let p = f64::from(n) / period;
            let p = p - p.floor();
            let o = e.next(1.0 - (2.0 * p - 1.0).abs());
            assert!(o.rose.is_none() || o.fell.is_none());
            rose.extend(o.rose.map(|f| (f64::from(n) - 1.0, f)));
            fell.extend(o.fell.map(|f| (f64::from(n) - 1.0, f)));
        }
        let rounds = (200_000.0 / period) as usize;
        for (found, at) in [(&rose, HIGH / 2.0), (&fell, 1.0 - LOW / 2.0)] {
            assert!(found.len().abs_diff(rounds) <= 1, "{period}: {} of {rounds}", found.len());
            for (i, (n, f)) in found.iter().enumerate() {
                let want = (i as f64 + at) * period;
                assert!((0.0..=1.0).contains(f), "{f}");
                // Straight between the samples, but for one either side of the triangle's own corner.
                let near = if period < 10.0 { 0.5 } else { 1e-6 };
                assert!((n + f - want).abs() < near, "{period} {i}: {} for {want}", n + f);
            }
        }
    }
}

#[test]
fn a_gate_that_jumps_is_found_the_same_way_through_each_time() {
    let mut e = Edge::default();
    let x: Vec<Edges> = [1.0, 1.0, 0.0, 0.0, 1.0].map(|x| e.next(x)).into();
    // High from the start is a rise: before it there was nothing.
    assert_eq!(x[0], Edges { rose: Some(0.6), fell: None });
    assert_eq!(x[1], Edges::default());
    assert_eq!(x[2], Edges { rose: None, fell: Some(0.6) });
    assert_eq!(x[3], Edges::default());
    assert_eq!(x[4], x[0]);
}

#[test]
fn the_marks_are_where_they_say_and_between_them_nothing_changes() {
    let mut e = Edge::default();
    let marks = [(0.599_999, false), (0.6, true), (0.400_001, true), (0.4, false), (0.599_999, false)];
    for (x, high) in marks {
        let was = e.high();
        let o = e.next(x);
        assert_eq!(e.high(), high, "{x}");
        assert_eq!((o.rose.is_some(), o.fell.is_some()), (high && !was, was && !high), "{x}");
    }
}

#[test]
fn a_noisy_line_about_a_half_makes_no_edges() {
    for start in [0.0, 1.0] {
        let mut e = Edge::default();
        e.next(start);
        for n in 0..100_000 {
            assert_eq!(e.next(between(0.45, 0.55, draw(1, 0, n, 0))), Edges::default(), "{start} {n}");
        }
        assert_eq!(e.high(), start == 1.0);
    }
}

#[test]
fn what_isnt_a_number_or_is_far_too_much_does_no_harm() {
    let mut e = Edge::default();
    let (nan, inf) = (f64::NAN, f64::INFINITY);
    for (x, high) in [(nan, false), (inf, true), (nan, true), (-inf, false), (inf, true), (0.0, false)] {
        let o = e.next(x);
        assert_eq!(e.high(), high, "{x}");
        for f in [o.rose, o.fell].into_iter().flatten() {
            assert!((0.0..=1.0).contains(&f), "{x}: {f}");
        }
    }
    // A sample that's missing leaves the line where it was.
    let mut e = Edge::default();
    e.next(0.5);
    e.next(nan);
    let f = e.next(0.7).rose.unwrap();
    assert!((f - 0.5).abs() < 1e-12, "{f}");
}

/// How long each stretch of 1 is.
fn stretches(x: &[f64]) -> Vec<usize> {
    x.split(|v| *v == 0.0).map(<[f64]>::len).filter(|n| *n > 0).collect()
}

#[test]
fn a_pulse_lasts_its_length_from_the_sample_it_was_fired_in() {
    // The last two are under a sample, and not a length at all: one sample each.
    for (length, n) in
        [(secs(0.001), 96), (secs(0.25), 24_000), (pulse::LENGTH, 96), (-30.0, 1), (f64::NAN, 1)]
    {
        let mut p = Pulse::new(RATE);
        let x: Vec<f64> = (0..60_000).map(|k| p.next(k == 10, length)).collect();
        assert!(x[..10].iter().all(|v| *v == 0.0) && x[10] == 1.0, "{length}");
        assert_eq!(stretches(&x), [n], "{length}");
    }
    // Longer than there are samples to count is only very long.
    let mut p = Pulse::new(RATE);
    assert!((0..1_000).all(|k| p.next(k == 0, f64::INFINITY) == 1.0));
}

#[test]
fn a_pulse_fired_while_its_out_lasts_from_there_and_a_length_moved_waits() {
    let mut p = Pulse::new(RATE);
    let ms = secs(0.001);
    let x: Vec<f64> = (0..1_000).map(|k| p.next(k == 0 || k == 50, ms)).collect();
    assert_eq!(stretches(&x), [146]);
    let mut p = Pulse::new(RATE);
    let x: Vec<f64> = (0..1_000).map(|k| p.next(k == 0, if k == 0 { ms } else { 0.0 })).collect();
    assert_eq!(stretches(&x), [96]);
    // One sample low between two is two.
    let mut p = Pulse::new(RATE);
    let x: Vec<f64> = (0..1_000).map(|k| p.next(k == 0 || k == 97, ms)).collect();
    assert_eq!(stretches(&x), [96, 96]);
}

/// Which of `n` edges a divider lets through, with samples between them that have none.
fn through(d: &mut Divide, n: usize) -> Vec<usize> {
    (0..n)
        .filter(|_| {
            let edge = d.next(true);
            assert!(!d.next(false) && !d.next(false));
            edge
        })
        .collect()
}

#[test]
fn a_divider_lets_every_nth_through_from_the_first() {
    let of = |every, offset, n| through(&mut Divide::new(every, offset), n);
    assert_eq!(of(3, 0, 300).len(), 100);
    assert_eq!(of(3, 0, 10), [0, 3, 6, 9]);
    assert_eq!(of(3, 2, 10), [2, 5, 8]);
    // All the way round is where it began.
    assert_eq!(of(3, 3, 10), of(3, 0, 10));
    assert_eq!(of(1, 0, 4), [0, 1, 2, 3]);
    assert_eq!(of(0, 5, 4), [0, 1, 2, 3]);
}

#[test]
fn a_divider_reset_starts_again_and_one_changed_keeps_its_place() {
    let mut d = Divide::new(4, 0);
    assert_eq!(through(&mut d, 6), [0, 4]);
    d.reset();
    assert_eq!(through(&mut d, 6), [0, 4]);
    // Six gone by. At 3 the seventh is one of its own; back at 4, the ninth is, as it would have been.
    d.every = 3;
    assert_eq!(through(&mut d, 1), [0]);
    d.every = 4;
    assert_eq!(through(&mut d, 6), [1, 5]);
}

/// The stages a stepper plays, one a clock, with samples between that change nothing.
fn played(s: &mut Stepper, n: usize) -> Vec<usize> {
    let mut one = || {
        let at = s.next(true, false);
        assert!([at; 3] == [(); 3].map(|()| s.next(false, false)));
        at
    };
    (0..n).map(|_| one()).collect()
}

#[test]
fn a_stepper_goes_the_way_its_told() {
    let of = |stages, dir, n| played(&mut Stepper::new(stages, dir), n);
    assert_eq!(of(4, Dir::Forward, 9), [0, 1, 2, 3, 0, 1, 2, 3, 0]);
    assert_eq!(of(4, Dir::Backward, 9), [3, 2, 1, 0, 3, 2, 1, 0, 3]);
    assert_eq!(of(4, Dir::Pendulum, 8), [0, 1, 2, 3, 2, 1, 0, 1]);
    assert_eq!(of(2, Dir::Pendulum, 5), [0, 1, 0, 1, 0]);
    for dir in [Dir::Forward, Dir::Backward, Dir::Pendulum, Dir::Random { seed: 1 }] {
        assert_eq!(of(1, dir, 4), [0; 4], "{dir:?}");
        assert_eq!(of(0, dir, 4), [0; 4], "{dir:?}");
        // No more than there may be.
        assert!(of(1_000, dir, 1_000).iter().all(|at| *at < STAGES), "{dir:?}");
    }
    assert_eq!(of(1_000, Dir::Forward, 65)[63..], [63, 0]);
}

#[test]
fn a_random_stepper_is_its_seeds_and_goes_everywhere_evenly() {
    let of = |seed, n| played(&mut Stepper::new(8, Dir::Random { seed }), n);
    let a = of(1, 80_000);
    assert_eq!(a, of(1, 80_000));
    assert_ne!(a[..100], of(2, 100)[..]);
    // 10,000 each, give or take four of its standard deviations (94).
    for stage in 0..8 {
        let n = a.iter().filter(|at| **at == stage).count();
        assert!(n.abs_diff(10_000) < 375, "{stage}: {n}");
    }
}

#[test]
fn a_reset_goes_to_the_first_and_the_next_clock_plays_it() {
    let random = Dir::Random { seed: 5 };
    for dir in [Dir::Forward, Dir::Backward, Dir::Pendulum, random] {
        let start = played(&mut Stepper::new(5, dir), 12);
        for gone in 0..12 {
            // Alone, and then clocked.
            let mut s = Stepper::new(5, dir);
            played(&mut s, gone);
            assert_eq!(s.next(false, true), start[0], "{dir:?} {gone}");
            assert_eq!(played(&mut s, 12), start, "{dir:?} {gone}");
            // In the same sample as a clock.
            let mut s = Stepper::new(5, dir);
            played(&mut s, gone);
            assert_eq!(s.next(true, true), start[0], "{dir:?} {gone}");
            assert_eq!(played(&mut s, 11), start[1..], "{dir:?} {gone}");
        }
    }
}

#[test]
fn a_stepper_changed_as_it_runs_goes_on_from_where_it_is() {
    let mut s = Stepper::new(8, Dir::Forward);
    assert_eq!(played(&mut s, 6), [0, 1, 2, 3, 4, 5]);
    s.dir = Dir::Backward;
    assert_eq!(played(&mut s, 2), [4, 3]);
    // The way it was going.
    s.dir = Dir::Pendulum;
    assert_eq!(played(&mut s, 5), [2, 1, 0, 1, 2]);
    // Fewer: never past the last, not even until the next clock.
    s.stages = 2;
    assert_eq!(s.next(false, false), 1);
    assert_eq!(played(&mut s, 3), [0, 1, 0]);
    // Changed before it has begun, it begins where the new way does.
    let mut s = Stepper::new(8, Dir::Forward);
    assert_eq!(s.next(false, false), 0);
    (s.dir, s.stages) = (Dir::Backward, 3);
    assert_eq!(played(&mut s, 3), [2, 1, 0]);
}

/// All four, one into the next, a block at a time: everything each gave, to the bit. No edge is 0.
fn chain(x: &[f64], block: usize) -> Vec<[u64; 5]> {
    let (mut edge, mut divide) = (Edge::default(), Divide::new(3, 1));
    let (mut steps, mut pulse) = (Stepper::new(7, Dir::Random { seed: 9 }), Pulse::new(RATE));
    let mut out = vec![];
    for block in x.chunks(block) {
        for x in block {
            let e = edge.next(*x);
            let beat = divide.next(e.rose.is_some());
            let at = steps.next(beat, e.fell.is_some_and(|f| f < 0.01));
            let gate = pulse.next(beat, *x - 11.0);
            let bits = |f: Option<f64>| f.map_or(0, f64::to_bits);
            out.push([bits(e.rose), bits(e.fell), beat.into(), at as u64, gate.to_bits()]);
        }
    }
    out
}

#[test]
fn the_same_at_any_block_size_and_on_a_fresh_run() {
    let x: Vec<f64> = (0..100_000).map(|n| between(-1.0, 2.0, draw(2, 0, n, 0))).collect();
    let whole = chain(&x, x.len());
    let edges = whole.iter().filter(|o| o[0] != 0).count();
    assert!(edges > 10_000 && whole.iter().any(|o| o[3] == 6), "{edges}: it hardly moved");
    for block in [1, 64, 1_024] {
        assert!(chain(&x, block) == whole, "{block}");
    }
}

#[test]
fn the_controls_are_sound_and_read_as_words() {
    for list in [pulse::controls(), divide::controls(), stepper::controls()] {
        check(list).unwrap();
    }
    let length = find(pulse::controls(), "length").unwrap();
    for (typed, want) in [("1 ms", 0.001), ("50 ms", 0.05), ("8 s", 8.0)] {
        let v = libm::exp2(length.parse(typed).unwrap());
        assert!((v / want - 1.0).abs() < 0.004, "{typed}: {v}");
    }
    assert_eq!(length.format(length.default), "\u{2212}9.97 (1.00 ms)");
    assert_eq!(find(divide::controls(), "every").unwrap().format(4.0), "4");
    let dir = find(stepper::controls(), "direction").unwrap();
    for (word, n) in [("forward", 0.0), ("backward", 1.0), ("pendulum", 2.0), ("random", 3.0)] {
        assert_eq!(dir.parse(word), Some(n));
    }
}

/// What each costs, printed and never judged: `cargo test -p synth-clock cost -- --nocapture`.
#[test]
fn cost_a_sample() {
    const N: u32 = 200_000;
    let time = |name: &str, f: &mut dyn FnMut(u32) -> f64| {
        let t = std::time::Instant::now();
        let mut sum = 0.0;
        for i in 0..N {
            sum += f(std::hint::black_box(i));
        }
        std::hint::black_box(sum);
        eprintln!("{name}: {:.1} ns a sample", t.elapsed().as_nanos() as f64 / f64::from(N));
    };
    // A clock of 100 samples, far faster than one that's played.
    let beat = |i: u32| i.is_multiple_of(100);
    let mut e = Edge::default();
    time("edge", &mut |i| e.next(f64::from(u8::from(i % 100 < 50))).rose.unwrap_or(0.0));
    let mut p = Pulse::new(RATE);
    time("pulse", &mut |i| p.next(beat(i), pulse::LENGTH));
    let mut d = Divide::new(3, 0);
    time("divide", &mut |i| f64::from(u8::from(d.next(beat(i)))));
    for dir in [Dir::Forward, Dir::Pendulum, Dir::Random { seed: 1 }] {
        let mut s = Stepper::new(8, dir);
        time(&format!("stepper, {dir:?}"), &mut |i| s.next(beat(i), false) as f64);
    }
}

/// Nothing here is late, and a pulse goes on after the sample that fired it by its tail.
#[test]
fn their_facts_hold() {
    use dsp_control::{Facts, Memory};
    for (name, f) in [("edge", Edge::FACTS), ("divide", Divide::FACTS), ("stepper", Stepper::FACTS)] {
        println!("{name}: {f:?}");
        assert_eq!((f, f.latency, f.memory), (Facts::SOURCE, 0, Memory::FromStart));
    }
    for length in [-12.0, -9.97, -3.0, f64::NAN] {
        let mut p = Pulse::new(48_000.0);
        let f = p.facts(length);
        println!("pulse: {f:?}");
        let y: Vec<f64> = (0..f.tail + 10).map(|k| p.next(k == 0, length)).collect();
        assert_eq!(y.iter().rposition(|v| *v > 0.0), Some(f.tail), "{length}");
    }
}
