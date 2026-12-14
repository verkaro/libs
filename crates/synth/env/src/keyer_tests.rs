use core_units::gain_to_db;

use crate::keyer::{FLOOR_DB, Keyer, Rates};

const RATE: f64 = 48_000.0;

/// Samples of `k` until `done`, as seconds.
fn until(k: &mut Keyer, r: &Rates, done: impl Fn(&Keyer) -> bool) -> f64 {
    for n in 1..(100.0 * RATE) as usize {
        k.advance(r);
        if done(k) {
            return n as f64 / RATE;
        }
    }
    panic!("never");
}

#[test]
fn it_rises_and_falls_in_its_times() {
    for (a, d) in [(0.002, 0.005), (0.08, 0.6), (2.0, 5.0)] {
        let r = Rates::new(a, d, RATE);
        let mut k = Keyer::default();
        assert!(k.at_rest());
        assert_eq!(k.advance(&r), 0.0);
        k.press();
        let up = until(&mut k, &r, |k| k.level() >= 1.0);
        assert!((up - a).abs() < 3.0 / RATE + a * 1e-6, "attack {a}: {up}");
        k.release();
        let down = until(&mut k, &r, Keyer::at_rest);
        assert!((down - d).abs() < 3.0 / RATE + d * 1e-6, "release {d}: {down}");
        assert_eq!(k.level(), 0.0);
    }
}

#[test]
fn it_is_linear_in_db() {
    let r = Rates::new(1.0, 1.0, RATE);
    let mut k = Keyer::default();
    k.press();
    for n in 0..48_000 {
        let v = k.advance(&r);
        let want = FLOOR_DB - FLOOR_DB * f64::from(n) / RATE;
        assert!((gain_to_db(v) - want).abs() < 1e-6, "{n}");
    }
}

#[test]
fn pressed_again_it_rises_from_where_it_is() {
    let r = Rates::new(0.5, 0.5, RATE);
    let mut k = Keyer::default();
    k.press();
    until(&mut k, &r, |k| k.level() >= 1.0);
    k.release();
    for _ in 0..12_000 {
        k.advance(&r);
    }
    let was = k.level();
    assert!((gain_to_db(was) + 30.0).abs() < 0.01);
    k.press();
    let next = k.advance(&r);
    assert!(next > was && gain_to_db(next) - gain_to_db(was) < 0.01, "{was} {next}");
    let up = until(&mut k, &r, |k| k.level() >= 1.0);
    assert!((up - 0.25).abs() < 0.001, "{up}");
}

#[test]
fn a_key_let_go_that_was_never_down_stays_at_rest() {
    let mut k = Keyer::default();
    k.release();
    assert!(k.at_rest());
}
