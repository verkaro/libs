//! The brief's checks for the LFO alone (`../dexter-family/BRIEF-futz-modulation.md`, section 7).

use super::*;

const RATES: [f64; 3] = [44_100.0, 48_000.0, 96_000.0];

/// How far on `b` is from `a`, in cycles, the shorter way round.
fn on(a: f64, b: f64) -> f64 {
    let d = b - a;
    d - d.round()
}

#[test]
fn the_place_is_the_sample_numbers_exactly() {
    for rate in RATES {
        for (hz, start) in [(0.47, 0.0), (0.02, 0.9), (5.63, 0.123_456_789), (20.0, 0.5), (1999.7, 0.3)] {
            let mut l = Lfo::new(hz, start, rate);
            for n in 0..200_000u64 {
                let x = start + n as f64 * hz / rate;
                assert_eq!(l.advance(), At { place: x - x.floor(), hz }, "{rate} {hz} at {n}");
            }
        }
    }
}

#[test]
fn a_part_run_alone_is_the_wholes_to_the_bit() {
    for rate in RATES {
        for hz in [0.02, 0.47, 5.5, 440.1] {
            let mut whole = Lfo::new(hz, 0.7, rate);
            let whole: Vec<At> = (0..100_000).map(|_| whole.advance()).collect();
            for from in [1usize, 63, 1_024, 54_321, 99_990] {
                // Told its start, its rate and where it is, in any order.
                let mut part = Lfo::new(1.0, 0.0, rate);
                part.start_at(from as u64);
                part.jump(hz);
                part.start(0.7);
                assert!(whole[from..].iter().all(|w| *w == part.advance()), "{rate} {hz} from {from}");
            }
        }
    }
}

/// Ten hours in at 20 Hz and 96 kHz the place is within a billionth of a cycle: worked out here in whole
/// numbers, 20/96000 being 1/4800.
#[test]
fn ten_hours_in_it_hasnt_drifted() {
    let far = 10 * 3600 * 96_000u64;
    let mut l = Lfo::new(20.0, 0.0, 96_000.0);
    l.start_at(far);
    for n in far..far + 10_000 {
        let exact = (n % 4_800) as f64 / 4_800.0;
        assert!(on(exact, l.advance().place).abs() < 1e-9, "at {n}");
    }
}

#[test]
fn a_new_rate_glides_there_without_a_step() {
    for rate in RATES {
        let glide = samples(GLIDE_S, rate);
        for (a, b) in [(0.5, 12.0), (12.0, 0.5), (0.0, 5.0), (5.0, 0.0), (0.02, 20.0), (30.0, 2000.0)] {
            let mut l = Lfo::new(a, 0.4, rate);
            for _ in 0..12_345 {
                l.advance();
            }
            let next = l.now();
            l.retarget(b);
            assert_eq!(l.now(), next, "the sample to come is where it was going to be, {a} to {b}");
            // Beside it, the rate summed a sample at a time, each step the rate half way along it.
            let mut sum = next.place;
            let mut was = l.advance();
            for k in 0..3 * glide {
                let hz = a + (b - a) * ((k as f64 + 0.5) / glide as f64).min(1.0);
                sum += hz / rate;
                let at = l.advance();
                let step = on(was.place, at.place);
                assert!(step >= -1e-12 && step < 2.0 * a.max(b) / rate, "{a} to {b}, {k}: {step}");
                assert!((step - hz / rate).abs() < 1e-12, "{a} to {b}, {k}: a step of {step}");
                assert!(on(sum, at.place).abs() < 1e-10, "{a} to {b}, {k}: off by {}", on(sum, at.place));
                assert!((at.hz - was.hz).abs() <= 1.000_001 * (b - a).abs() / glide as f64);
                was = at;
                assert_eq!(l.done(), k + 2 >= glide, "{k}");
            }
            assert_eq!((was.hz, l.target()), (b, b));
        }
    }
}

/// A knob held and turned: a new rate every 2 ms, each before the last has arrived.
#[test]
fn a_rate_changed_while_it_glides_goes_on_from_there() {
    let rate = 48_000.0;
    let mut l = Lfo::new(0.5, 0.0, rate);
    let mut was = l.advance();
    for k in 0..200 {
        l.retarget(if k % 7 < 3 { 12.0 - 0.05 * k as f64 } else { 0.5 + 0.05 * k as f64 });
        for _ in 0..96 {
            let at = l.advance();
            let step = on(was.place, at.place);
            assert!(step > 0.0 && step < 2.0 * 12.0 / rate, "{k}: {step}");
            assert!((at.hz - was.hz).abs() <= 1.000_001 * 12.0 / 480.0, "{k}: {} to {}", was.hz, at.hz);
            was = at;
        }
    }
}

/// A unit is given all its settings whenever one of them changes.
#[test]
fn the_rate_it_has_already_changes_nothing() {
    let mut a = Lfo::new(0.47, 0.2, 44_100.0);
    let mut b = a;
    for n in 0..50_000 {
        if n == 20_000 {
            a.retarget(3.0);
            b.retarget(3.0);
        }
        if n % 64 == 0 {
            b.retarget(b.target());
        }
        assert_eq!(a.advance(), b.advance(), "at {n}");
    }
}

#[test]
fn told_where_it_is_it_has_settled() {
    let mut l = Lfo::new(1.0, 0.0, 48_000.0);
    l.retarget(2.0);
    l.start_at(6_000);
    assert_eq!((l.done(), l.now()), (true, At { place: 0.25, hz: 2.0 }));
}

/// solana's loop as its `chorus.rs` and `ensemble.rs` have it (13dd17e), for a million samples.
#[test]
fn counted_is_solanas_to_the_bit() {
    for rate in RATES {
        // The last lands on 1 itself, every fourth sample.
        for (hz, start) in [(0.47, 0.271_828), (0.6, 0.999_999_9), (5.63, 7.654_321), (rate / 4.0, 0.25)] {
            let (mut place, step): (f64, f64) = (start - f64::floor(start), hz / rate);
            let mut c = Counted::new(hz, start, rate);
            for n in 0..1_000_000 {
                assert_eq!(c.advance().to_bits(), place.to_bits(), "{rate} {hz} at {n}");
                place += step;
                if place >= 1.0 {
                    place -= 1.0;
                }
            }
        }
    }
}

#[test]
fn the_two_forms_are_the_same_wave() {
    for rate in RATES {
        for hz in [0.47, 0.6, 5.63] {
            let (mut l, mut c) = (Lfo::new(hz, 0.3, rate), Counted::new(hz, 0.3, rate));
            for n in 0..1_000_000 {
                assert!(on(l.advance().place, c.advance()).abs() < 1e-9, "{rate} {hz} at {n}");
            }
        }
    }
}

#[test]
fn each_shape_goes_from_minus_one_to_one_and_crosses_where_the_sine_does() {
    for shape in [Shape::Sine, Shape::Triangle, Shape::Square] {
        for hz in [0.0, 0.5, 5.0, 20.0, 249.0, 2_000.0] {
            let at = |place: f64| At { place, hz }.wave(shape);
            assert!((at(0.25) - 1.0).abs() < 1e-15 && (at(0.75) + 1.0).abs() < 1e-15, "{shape:?} {hz}");
            for k in 0..=1_000 {
                let p = k as f64 / 2_002.0;
                assert!(at(p).abs() <= 1.0);
                assert!((at(p) + at(p + 0.5)).abs() < 1e-9, "{shape:?} {hz} at {p}: its halves are alike");
                assert!(at(p) >= 0.0, "{shape:?} {hz} at {p}");
            }
            if hz > 0.0 || shape != Shape::Square {
                assert!(at(0.0).abs() < 1e-12 && at(0.5).abs() < 1e-12, "{shape:?} {hz}");
            }
        }
    }
    let tri = |place| At { place, hz: 1.0 }.wave(Shape::Triangle);
    assert_eq!([tri(0.125), tri(0.375), tri(0.625), tri(0.875)], [0.5, 0.5, -0.5, -0.5]);
}

/// Its edges are 2 ms at any rate, a raised cosine, and flat between.
#[test]
fn a_squares_edges_are_two_milliseconds() {
    for hz in [0.5, 5.0, 20.0] {
        let at = |secs: f64| At { place: frac(secs * hz), hz }.wave(Shape::Square);
        let half = 0.5 / hz; // half a cycle, seconds
        for k in -20..=20 {
            let t = k as f64 * 1e-4;
            let want = if t.abs() >= 1e-3 { t.signum() } else { -libm::cos(PI * (t + 1e-3) / EDGE_S) };
            assert!((at(t) - want).abs() < 1e-9, "{hz} Hz, {t} s: {} for {want}", at(t));
            assert!((at(half + t) + want).abs() < 1e-9, "{hz} Hz, {t} s past half way");
        }
    }
    // Where the edges meet, it's the sine.
    for k in 0..100 {
        let a = At { place: k as f64 / 100.0, hz: 400.0 };
        assert!((a.wave(Shape::Square) - a.wave(Shape::Sine)).abs() < 1e-14);
    }
}

#[test]
fn ahead_is_further_round() {
    let a = At { place: 0.75, hz: 2.0 };
    assert_eq!(a.ahead(0.5), At { place: 0.25, hz: 2.0 });
    assert_eq!(a.ahead(-1.0), a);
    assert_eq!(At { place: 0.0, hz: 2.0 }.ahead(-1e-20).place, 0.0, "never 1");
    assert_eq!(Lfo::new(1.0, -0.25, 48_000.0).now().place, 0.75);
}
