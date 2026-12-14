use std::f64::consts::PI;

use analyze_testkit::measure::tone;

use crate::divide::{Divider, OCTAVES, saws};

const RATE: u32 = 96_000;
const N: usize = 96_000;

/// Each octave's square and saw, from a master at `hz`.
fn render(hz: f64, n: usize) -> (Vec<Vec<f64>>, Vec<Vec<f64>>) {
    let mut d = Divider::new(5.1);
    let (mut sq, mut sw) = ([0.0; 6], [0.0; 6]);
    let mut squares = vec![Vec::new(); 6];
    let mut out = vec![Vec::new(); 6];
    for _ in 0..n {
        d.next(hz / RATE as f64, &mut sq);
        saws(&sq, &mut sw);
        for k in 0..6 {
            squares[k].push(sq[k]);
            out[k].push(sw[k]);
        }
    }
    (squares, out)
}

#[test]
fn each_octave_is_a_square_at_half_the_one_above() {
    let (squares, _) = render(3200.0, N);
    for (k, x) in squares.iter().enumerate() {
        let hz = 3200.0 / f64::from(1 << k);
        let a = tone(x, hz, RATE, 0, N).0;
        assert!((a - 4.0 / PI).abs() < 0.01, "octave {k}: {a}");
        assert!(tone(x, hz * 2.0, RATE, 0, N).0 < 1e-3, "octave {k} has an even harmonic");
        let mean = x.iter().sum::<f64>() / N as f64;
        assert!(mean.abs() < 1e-3, "octave {k}: mean {mean}");
    }
}

/// Measured low down, where the corrections take next to nothing off the top: a saw's
/// harmonics are 2/(πh); one `k` octaves down lacks the multiples of 2^(k+1).
#[test]
fn a_saw_has_a_saws_harmonics_up_to_the_masters() {
    let (_, out) = render(320.0, N);
    for (k, x) in out.iter().enumerate() {
        let hz = 320.0 / f64::from(1 << k);
        for h in 1..=10u32 {
            let a = tone(x, hz * f64::from(h), RATE, 0, N).0;
            let want = if h % (2 << k) == 0 { 0.0 } else { 2.0 / (PI * f64::from(h)) };
            assert!((a - want).abs() < 0.01, "octave {k}, harmonic {h}: {a} not {want}");
        }
    }
}

/// An octave's edges come only where the master's cycle starts or half way: at the start for
/// every octave below the first, so no two octaves can drift apart. Checked over a long run at
/// a step that lands nowhere exactly.
#[test]
fn the_octaves_stay_locked_to_the_master() {
    let step = 8_372.018_089_6 / 48_000.0;
    let mut d = Divider::new(0.0);
    let mut sq = [0.0; OCTAVES];
    let mut master = 0.0f64;
    for n in 0..2_000_000u32 {
        let (cycle, p) = (master.floor(), master - master.floor());
        d.next(step, &mut sq);
        master += step;
        // Away from the edges, each square says which half of its own cycle it's in.
        if p < step * 1.01 || p > 1.0 - step * 1.01 {
            continue;
        }
        for (k, v) in sq.iter().enumerate().take(10).skip(1) {
            let at = (cycle + p) / f64::from(1 << k);
            let want = if at - at.floor() < 0.5 { 1.0 } else { -1.0 };
            assert_eq!(*v, want, "sample {n}, octave {k}");
        }
    }
}

#[test]
fn more_octaves_than_it_has_are_left_alone() {
    let mut d = Divider::new(0.25);
    let mut sq = [7.0; OCTAVES + 2];
    d.next(0.1, &mut sq);
    assert_eq!(&sq[OCTAVES..], &[7.0, 7.0]);
    assert!(sq[..OCTAVES].iter().all(|v| v.abs() <= 1.0));
}
