use core_rng::{between, draw};
use dsp_control::{check, find};
use synth_env::slope::{self, Curve, Slope};

use crate::{Fluctuating, Hold, Mode, Quantized, Stored, fluctuating, hold, quantized, stored};

const RATE: f64 = 96_000.0;

/// The first `n` values at a spread, one an edge.
fn values(seed: u64, voice: u64, spread: f64, n: usize) -> Vec<f64> {
    let mut s = Stored::new(seed, voice);
    (0..n).map(|_| s.next(true, spread)).collect()
}

#[test]
fn a_sample_is_kept_from_each_rise_and_a_track_follows_while_high() {
    let gate = [0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.5, 1.0];
    let run = |mode| {
        let mut h = Hold::new(mode);
        gate.iter().enumerate().map(|(n, g)| h.next(n as f64 + 1.0, *g)).collect::<Vec<_>>()
    };
    assert_eq!(run(Mode::Sample), [0.0, 2.0, 2.0, 2.0, 2.0, 6.0, 6.0, 6.0, 9.0]);
    assert_eq!(run(Mode::Track), [0.0, 2.0, 3.0, 3.0, 3.0, 6.0, 6.0, 6.0, 9.0]);
}

#[test]
fn a_hold_of_a_constant_is_that_constant() {
    for mode in [Mode::Sample, Mode::Track] {
        for x in [0.3, -1.0, 1e-300, 440.0] {
            let mut h = Hold::new(mode);
            // High from the start, and then any gate at all.
            assert_eq!(h.next(x, 1.0), x);
            assert!((0..10_000).all(|n| h.next(x, between(-1.0, 2.0, draw(1, 0, n, 0))) == x), "{x}");
        }
    }
}

#[test]
fn a_hold_never_takes_what_isnt_a_number_and_changes_its_mode_in_place() {
    let mut h = Hold::new(Mode::Track);
    h.next(0.5, 1.0);
    for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert_eq!(h.next(x, 1.0), 0.5);
    }
    // The gate has been high all along, so there's no rise for a sample to be taken at.
    h.mode = Mode::Sample;
    assert_eq!(h.next(0.7, 1.0), 0.5);
    h.mode = Mode::Track;
    assert_eq!(h.next(0.8, 1.0), 0.8);
}

#[test]
fn a_stored_value_waits_at_0_and_moves_only_at_an_edge() {
    let mut s = Stored::new(1, 0);
    assert!((0..100).all(|_| s.next(false, 0.0) == 0.0));
    for want in values(1, 0, 0.0, 100) {
        assert_eq!(s.next(true, 0.0), want);
        // Nor does a spread moved meanwhile change it.
        assert!([0.0, 0.5, 1.0].iter().all(|spread| s.next(false, *spread) == want));
    }
}

#[test]
fn a_seeds_sequence_is_its_own_and_so_is_a_voices() {
    let a = values(1, 0, 0.3, 10_000);
    assert_eq!(a, values(1, 0, 0.3, 10_000));
    for (seed, voice) in [(2, 0), (1, 1), (0, 1)] {
        let b = values(seed, voice, 0.3, 10_000);
        assert!(a.iter().zip(&b).all(|(a, b)| a != b), "{seed} {voice}");
        let both = a.iter().zip(&b).map(|(a, b)| a * b).sum::<f64>();
        let each = a.iter().map(|a| a * a).sum::<f64>();
        assert!((both / each).abs() < 0.05, "{seed} {voice}: {}", both / each);
    }
    // And these, for good: a recipe that's kept plays the values it was kept with.
    assert_eq!(values(1, 0, 0.0, 4), PINNED);
}

/// Worked out apart, by the same hash written again.
const PINNED: [f64; 4] =
    [-0.6312666514008465, -0.15357710360834553, -0.9962200663715197, -0.3621821880577678];

/// The furthest the sorted `x` is from a distribution, Kolmogorov and Smirnov's distance.
fn distance(x: &mut [f64], cdf: impl Fn(f64) -> f64) -> f64 {
    x.sort_unstable_by(f64::total_cmp);
    let n = x.len() as f64;
    x.iter().enumerate().fold(0.0, |far: f64, (i, v)| {
        let p = cdf(*v);
        far.max(p - i as f64 / n).max((i + 1) as f64 / n - p)
    })
}

#[test]
fn a_million_values_lie_as_the_spread_says() {
    for spread in [0.0, 0.5, 1.0] {
        let within = |a: f64| libm::pow(a, 1.0 / (1.0 + 4.0 * spread));
        let mut x = values(7, 0, spread, 1_000_000);
        assert!(x.iter().all(|v| (-1.0..=1.0).contains(v)));
        let signed = distance(&mut x, |v| 0.5 + 0.5 * within(v.abs()).copysign(v));
        x.iter_mut().for_each(|v| *v = v.abs());
        let size = distance(&mut x, within);
        eprintln!(
            "spread {spread}: {signed:.5} from its shape, {size:.5} by size, half within {}",
            x[500_000]
        );
        assert!(signed < 0.002 && size < 0.002, "{spread}: {signed} {size}");
    }
}

#[test]
fn a_spread_past_its_ends_is_at_them() {
    let of = |spread| values(3, 0, spread, 1_000);
    for low in [-1.0, f64::NEG_INFINITY, f64::NAN] {
        assert_eq!(of(low), of(0.0), "{low}");
    }
    for high in [1.5, f64::INFINITY] {
        assert_eq!(of(high), of(1.0), "{high}");
    }
}

#[test]
fn a_quantized_value_is_the_nearest_of_its_levels_and_no_other() {
    for levels in [2, 3, 5, 8, 64] {
        let last = f64::from(levels - 1);
        let all: Vec<f64> = (0..levels).map(|k| (2.0 * f64::from(k) - last) / last).collect();
        assert_eq!((all[0], all[all.len() - 1]), (-1.0, 1.0));
        let mut q = Quantized::new(levels, 4, 2);
        assert_eq!(q.next(false, 0.0), 0.0);
        let mut seen = vec![0; all.len()];
        for v in values(4, 2, 0.0, 100_000) {
            let got = q.next(true, 0.0);
            assert_eq!(q.next(false, 1.0), got);
            seen[all.iter().position(|l| *l == got).unwrap_or_else(|| panic!("{levels}: {got}"))] += 1;
            assert!((got - v).abs() <= 1.0 / last + 1e-12, "{levels}: {got} for {v}");
        }
        // The two ends half as often as the rest, give or take five standard deviations.
        for (k, n) in seen.iter().enumerate() {
            let share = if k == 0 || k == all.len() - 1 { 0.5 } else { 1.0 };
            let want = 100_000.0 * share / last;
            assert!((f64::from(*n) - want).abs() < 5.0 * want.sqrt(), "{levels}, {k}: {n} for {want}");
        }
    }
}

#[test]
fn levels_may_change_and_one_is_the_middle() {
    let mut q = Quantized::new(2, 1, 0);
    let first = q.next(true, 0.0);
    assert_eq!(first.abs(), 1.0);
    for levels in [1, 0] {
        q.levels = levels;
        // Not until there's a value to draw.
        let mut q = q;
        assert_eq!(q.next(false, 0.0), first);
        assert_eq!(q.next(true, 0.0), 0.0);
    }
    q.levels = u32::MAX;
    assert!((0..1_000).all(|_| q.next(true, 0.0).abs() <= 1.0));
}

#[test]
fn a_fluctuating_value_goes_to_each_stored_one_in_its_time() {
    // An edge every tenth of a second, and a tenth to get there.
    let (mut f, time, gap) = (Fluctuating::new(5, 0, RATE), libm::log2(0.1), 9_600);
    let mut last = 0.0;
    for want in values(5, 0, 0.0, 50) {
        let x: Vec<f64> = (0..gap).map(|n| f.next(n == 0, 0.0, time)).collect();
        let left = (want - x[gap - 1]).abs() / (want - last).abs();
        assert!((left - 0.01).abs() < 1e-3, "{left}");
        // Straight there: never back, never past.
        assert!(x.windows(2).all(|w| (w[1] - w[0]) * (want - last) > 0.0));
        last = x[gap - 1];
    }
}

#[test]
fn a_fluctuating_value_never_jumps_or_leaves_its_range() {
    let (mut f, mut s) = (Fluctuating::new(6, 0, RATE), Stored::new(6, 0));
    let mut slew = Slope::new(slope::Mode::Slew, Curve::Exp, Curve::Exp, RATE);
    let mut last = 0.0;
    for n in 0..1_000_000 {
        // Its time swept from 10 ms to 1 s and back, twice a second.
        let time = -3.32 + 3.32 * libm::sin(n as f64 * 1.3e-4);
        let edge = n % 7_001 == 0;
        let x = f.next(edge, 0.2, time);
        assert!(x.abs() <= 1.0);
        // The fastest it may go, from one end to the other in 10 ms: 4.6 / 960 of 2.
        assert!((x - last).abs() < 0.0097, "{n}: {last} to {x}");
        assert_eq!(x, slew.next(s.next(edge, 0.2), 0.0, time, time).level);
        last = x;
    }
}

/// All four, a block at a time: everything each gave, to the bit.
fn all(gates: &[f64], block: usize) -> Vec<[u64; 5]> {
    let mut edge = synth_clock::Edge::default();
    let (mut sample, mut track) = (Hold::new(Mode::Sample), Hold::new(Mode::Track));
    let (mut s, mut q) = (Stored::new(9, 1), Quantized::new(5, 9, 2));
    let mut f = Fluctuating::new(9, 3, RATE);
    let mut out = vec![];
    for block in gates.chunks(block) {
        for g in block {
            let e = edge.next(*g).rose.is_some();
            let wander = f.next(e, 0.1, *g - 8.0);
            let x = [s.next(e, *g), q.next(e, 0.0), wander, sample.next(wander, *g), track.next(wander, *g)];
            out.push(x.map(f64::to_bits));
        }
    }
    out
}

#[test]
fn the_same_at_any_block_size_and_on_a_fresh_run() {
    let gates: Vec<f64> = (0..100_000).map(|n| between(-1.0, 2.0, draw(2, 0, n, 0))).collect();
    let whole = all(&gates, gates.len());
    let moved = whole.windows(2).filter(|w| w[0][0] != w[1][0]).count();
    assert!(moved > 10_000, "{moved}: it hardly moved");
    for block in [1, 64, 1_024] {
        assert!(all(&gates, block) == whole, "{block}");
    }
}

#[test]
fn the_controls_are_sound_and_read_as_words() {
    for list in [hold::controls(), stored::controls(), quantized::controls(), fluctuating::controls()] {
        check(list).unwrap();
    }
    let mode = find(hold::controls(), "mode").unwrap();
    assert_eq!((mode.parse("sample"), mode.parse("track")), (Some(0.0), Some(1.0)));
    let time = find(fluctuating::controls(), "time").unwrap();
    for (typed, want) in [("50 ms", 0.05), ("2 s", 2.0)] {
        let v = libm::exp2(time.parse(typed).unwrap());
        assert!((v / want - 1.0).abs() < 0.004, "{typed}: {v}");
    }
    assert_eq!(find(quantized::controls(), "levels").unwrap().format(5.0), "5");
    assert!(find(stored::controls(), "spread").is_some());
}

/// What each costs, printed and never judged: `cargo test -p synth-random cost -- --nocapture`.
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
    let mut h = Hold::new(Mode::Sample);
    time("hold", &mut |i| h.next(f64::from(i), f64::from(u8::from(i % 100 < 50))));
    let mut s = Stored::new(1, 0);
    time("stored", &mut |i| s.next(beat(i), 0.5));
    let mut q = Quantized::new(8, 1, 0);
    time("quantized", &mut |i| q.next(beat(i), 0.5));
    let mut f = Fluctuating::new(1, 0, RATE);
    time("fluctuating", &mut |i| f.next(beat(i), 0.5, -1.32));
    let mut f = Fluctuating::new(1, 0, RATE);
    time("fluctuating, its time moving", &mut |i| f.next(beat(i), 0.5, -1.32 - f64::from(i) * 1e-6));
}

/// Nothing here is late: a new value is out in its edge's own sample, or on its way to it.
#[test]
fn their_facts_hold() {
    use dsp_control::{Facts, Memory};
    let all = [("hold", Hold::FACTS), ("stored", Stored::FACTS), ("quantized", Quantized::FACTS)];
    for (name, f) in all.into_iter().chain([("fluctuating", Fluctuating::FACTS)]) {
        println!("{name}: {f:?}");
        assert_eq!((f, f.latency, f.memory), (Facts::SOURCE, 0, Memory::FromStart));
    }
    assert_eq!(Hold::new(Mode::Sample).next(0.4, 1.0), 0.4);
    assert_ne!(Stored::new(1, 0).next(true, 0.0), 0.0);
    assert_ne!(Fluctuating::new(1, 0, 48_000.0).next(true, 0.0, -3.0), 0.0);
}
