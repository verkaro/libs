use super::keys::*;
use super::*;

const RATE: f64 = 96_000.0;

/// Samples until `done`, as seconds.
fn until(c: &mut Contour, s: &Steps, done: impl Fn(f64) -> bool) -> f64 {
    for n in 1..(100.0 * RATE) as usize {
        if done(c.advance(s)) {
            return n as f64 / RATE;
        }
    }
    panic!("never");
}

#[test]
fn attack_decay_and_release_take_their_times() {
    for (a, d, r) in [(0.001, 0.004, 0.004), (0.05, 0.3, 0.1), (2.0, 10.0, 5.0)] {
        let s = Steps::new(a, d, 0.25, r, RATE);
        let mut c = Contour::default();
        assert!(c.at_rest());
        c.trigger();
        let up = until(&mut c, &s, |v| v >= 1.0);
        assert!((up / a - 1.0).abs() < 0.02, "attack {a}: {up}");
        let down = until(&mut c, &s, |v| v <= 0.25 + 0.75 / 100.0);
        assert!((down / d - 1.0).abs() < 0.02, "decay {d}: {down}");
        // Held at the sustain.
        for _ in 0..(5.0 * d * RATE) as usize {
            c.advance(&s);
        }
        assert_eq!(c.level(), 0.25);
        c.release();
        let off = until(&mut c, &s, |v| v <= 0.25 / 100.0);
        assert!((off / r - 1.0).abs() < 0.02, "release {r}: {off}");
        until(&mut c, &s, |v| v == 0.0);
        assert!(c.at_rest());
    }
}

/// An RC charge is fastest at the start.
#[test]
fn the_attack_curves_like_a_charge() {
    let s = Steps::new(0.1, 1.0, 1.0, 1.0, RATE);
    let mut c = Contour::default();
    c.trigger();
    let mut half = 0.0;
    for _ in 0..(0.05 * RATE) as usize {
        half = c.advance(&s);
    }
    assert!(half > 0.6 && half < 0.75, "{half}");
}

#[test]
fn a_trigger_climbs_from_where_the_level_is() {
    let s = Steps::new(0.1, 0.1, 0.5, 1.0, RATE);
    let mut c = Contour::default();
    c.trigger();
    until(&mut c, &s, |v| v >= 1.0);
    c.release();
    let low = c.advance(&s);
    c.trigger();
    assert!(c.advance(&s) >= low);
}

#[test]
fn a_glide_takes_its_time_whatever_the_way() {
    for (secs, far) in [(0.001, 1.0), (0.5, 1.0), (0.5, -4.0), (10.0, 2.0)] {
        let mut g = Glide::new(5.0);
        g.set(secs, RATE);
        let n = (1..).find(|_| (5.0 + far - g.advance(5.0 + far)).abs() <= far.abs() / 100.0).unwrap();
        assert!((n as f64 / RATE / secs - 1.0).abs() < 0.02, "{secs} {far}");
    }
    let mut g = Glide::new(0.0);
    g.set(0.0, RATE);
    assert_eq!(g.advance(3.0), 3.0);
}

#[test]
fn low_priority_and_single_triggering_let_legato_sing() {
    let mut k = Keys::default();
    assert_eq!(k.press(60), Now { key: 60, gate: true, trigger: true });
    // A higher key changes nothing; a lower one takes over, without a new start.
    assert_eq!(k.press(64), Now { key: 60, gate: true, trigger: false });
    assert_eq!(k.press(55), Now { key: 55, gate: true, trigger: false });
    assert_eq!(k.release(55), Now { key: 60, gate: true, trigger: false });
    assert_eq!(k.release(60), Now { key: 64, gate: true, trigger: false });
    // The release falls away at the last key's pitch.
    assert_eq!(k.release(64), Now { key: 64, gate: false, trigger: false });
    assert_eq!(k.press(67), Now { key: 67, gate: true, trigger: true });
}

#[test]
fn last_priority_and_multiple_triggering() {
    let mut k = Keys::default();
    (k.priority, k.trigger) = (Priority::Last, Trigger::Multiple);
    assert!(k.press(60).trigger);
    assert_eq!(k.press(64), Now { key: 64, gate: true, trigger: true });
    // Falling back to a held key isn't a press.
    assert_eq!(k.release(64), Now { key: 60, gate: true, trigger: false });
    // With the low note kept, a higher press starts nothing: what sounds hasn't changed.
    let mut k = Keys::default();
    k.trigger = Trigger::Multiple;
    k.press(60);
    assert!(!k.press(64).trigger);
    assert!(k.press(50).trigger);
}

#[test]
fn the_pedal_holds_the_gate() {
    let mut k = Keys::default();
    k.press(60);
    assert!(k.pedal(true).gate);
    assert_eq!(k.release(60), Now { key: 60, gate: true, trigger: false });
    // A key with none held starts again, pedal or not.
    assert!(k.press(62).trigger);
    k.release(62);
    assert!(!k.pedal(false).gate);
    // The pedal alone holds nothing.
    assert!(!k.pedal(true).gate);
}

#[test]
fn keys_released_that_werent_held_and_pressed_twice_are_counted_once() {
    let mut k = Keys::default();
    assert!(!k.release(40).gate);
    k.press(60);
    k.press(60);
    assert_eq!(k.held(), 1);
    for n in 0..=255u8 {
        k.press(n);
    }
    assert_eq!(k.held(), 128);
    assert!(!k.all_off().gate && k.held() == 0);
}
