//! The hold alone (`BRIEF-futz-crush.md`, section 7): its places counted and worked out, its edges'
//! sums, and a tone held, against the formula for what a hold does to it.

use std::f64::consts::PI;

use analyze_testkit::measure::spectrum;
use analyze_testkit::signal::sine;

use super::*;

/// Ten minutes at four times 44.1 kHz.
#[test]
fn a_place_from_its_number_is_the_place_counted() {
    let (hz, rate) = (8_000.0, 4.0 * 44_100.0);
    let mut counted = Place::default();
    for n in 0..600 * 4 * 44_100u64 {
        let placed = Place::default().after(n, hz, rate);
        assert!(
            placed.k == counted.k && placed.past.to_bits() == counted.past.to_bits(),
            "{n}: {placed:?}, {counted:?}"
        );
        counted = counted.next(hz, rate);
    }
    assert_eq!(counted, Place { k: 600 * 8_000, past: 0.0 });
}

/// Any rate, whole or not: a value every `rate / hz` samples, each taken within the sample before
/// the first to hold it. Far into a sound too.
#[test]
fn a_value_is_taken_just_before_it_is_first_held() {
    for rate in [4.0 * 44_100.0, 4.0 * 48_000.0, 4.0 * 96_000.0] {
        for hz in [250.0, 8_000.0, 11_025.0, 8_000.0 * libm::pow(2.0, 1.0 / 12.0), 20_000.0] {
            for from in [1u64, 10 * 3600 * 4 * 96_000] {
                let mut was = Place::default().after(from - 1, hz, rate);
                for n in from..from + 20_000 {
                    let now = Place::default().after(n, hz, rate);
                    assert!((0.0..rate).contains(&now.past), "{hz} at {n}: {now:?}");
                    assert!(now.k == was.k || now.k == was.k + 1, "{hz} at {n}: {was:?}, {now:?}");
                    if now.k > was.k {
                        let taken = now.k as f64 * rate / hz;
                        let ago = now.ago(hz);
                        assert!((0.0..=1.0).contains(&ago));
                        assert!((n as f64 - ago - taken).abs() < 1e-4, "{hz} at {n}: {ago}, {taken}");
                    }
                    was = now;
                }
            }
        }
    }
}

/// From a place part way, as after a glide: the same as going on counting.
#[test]
fn a_place_goes_on_from_another() {
    let rate = 4.0 * 48_000.0;
    let mut at = Place::default();
    for i in 0..960 {
        at = at.next(8_000.0 - f64::from(i), rate);
    }
    let from = at;
    for n in 0..100_000 {
        assert_eq!(from.after(n, 3_000.0, rate).k, at.k, "{n}");
        assert!((from.after(n, 3_000.0, rate).past - at.past).abs() < 1e-5, "{n}");
        at = at.next(3_000.0, rate);
    }
}

#[test]
fn a_value_is_read_on_the_line_between_two_samples() {
    assert_eq!(value(0.3, 0.7, 0.0), 0.7);
    assert_eq!(value(1.0, 3.0, 0.25), 2.5);
    assert_eq!(value(1.0, 3.0, 1.0), 1.0);
}

/// The jump is all there, in three parts, and its middle is where the edge is.
#[test]
fn an_edge_spreads_its_jump_and_no_more() {
    for h in [1.0, -0.5, 0.25] {
        for i in 0..=64 {
            let ago = f64::from(i) / 64.0;
            let (before, at) = edge(h, ago);
            // The staircase goes 0, 0, h, h, the edge between its middle two.
            let y = [0.0, before, h + at, h];
            let steps = [y[1] - y[0], y[2] - y[1], y[3] - y[2]];
            assert_eq!(steps.iter().sum::<f64>(), h, "{h}, {ago}");
            assert!(steps.iter().all(|s| s * h >= 0.0), "{h}, {ago}: {steps:?}");
            // As much sound as a jump `ago` before the second sample has.
            assert_eq!(before + at, h * (ago - 0.5), "{h}, {ago}");
        }
    }
}

/// A second of a 1 kHz tone at −6 dBFS, at four times `rate`, held at `hz`: its spectrum up to
/// 20 kHz, a hertz a bin.
fn held(rate: u32, hz: f64) -> Vec<f64> {
    let fast = 4 * rate;
    let n = fast as usize;
    // Round once first, so the second kept starts as it ends.
    let x = sine(1_000.0, 0.5, 2 * n, fast);
    let mut y = vec![0.0; 2 * n];
    let mut old = 0.0;
    let mut was = Place::default();
    for i in 1..2 * n {
        let now = Place::default().after(i as u64, hz, f64::from(fast));
        if now.k > was.k {
            let ago = now.ago(hz);
            let new = value(x[i - 1], x[i], ago);
            let (before, at) = edge(new - old, ago);
            y[i - 1] += before;
            y[i] += at;
            old = new;
        }
        y[i] += old;
        was = now;
    }
    let mut lines = spectrum(&y[n..]);
    lines.truncate(20_001);
    lines
}

/// The pieces together, before there's a unit: every line is `sinc(line / hold rate)` of the tone,
/// and there's nothing of the host's own rate. The brief's figures are the unit's, after the trip
/// back down; this is the hold's own part of them.
#[test]
fn a_tone_held_is_the_formulas_and_nothing_else() {
    let db = |v: f64| 20.0 * libm::log10(v.max(1e-15));
    for (rate, hz, other) in
        [(44_100, 8_000, -80.0), (48_000, 8_000, -95.0), (96_000, 8_000, -95.0), (44_100, 11_025, -80.0)]
    {
        let lines = held(rate, f64::from(hz));
        let sinc = |line: usize| {
            let x = PI * line as f64 / f64::from(hz);
            db((libm::sin(x) / x).abs())
        };
        let hz = hz as usize;
        let tone = db(lines[1_000] / 0.5);
        assert!((tone - sinc(1_000)).abs() < 0.02, "{rate}, {hz}: the tone {tone}");
        let mut own = vec![0, 1_000];
        for m in 1..=20_000 / hz + 1 {
            for line in [m * hz - 1_000, m * hz + 1_000] {
                own.push(line);
                if line <= 20_000 && m <= 2 {
                    let off = db(lines[line] / 0.5) - sinc(line);
                    println!("{rate}, held at {hz}: {line} Hz, {off:+.2} dB from the formula");
                    // An edge over two samples is a little soft, more so the higher the line:
                    // 0.13 dB at 12,025 Hz and 0.27 at 17 kHz, at 44.1 kHz.
                    assert!(
                        off.abs()
                            < if m > 1 {
                                0.4
                            } else if hz > 8_000 {
                                0.15
                            } else {
                                0.1
                            },
                        "{rate}, {hz}: {line} Hz, {off}"
                    );
                }
            }
        }
        let worst = (20..lines.len())
            .filter(|line| !own.contains(line))
            .max_by(|a, b| lines[*a].total_cmp(&lines[*b]))
            .unwrap();
        println!("{rate}, held at {hz}: the worst other line {worst} Hz, {:.1} dBFS", db(lines[worst]));
        assert!(db(lines[worst]) < other, "{rate}, {hz}: {worst} Hz, {}", db(lines[worst]));
    }
}
