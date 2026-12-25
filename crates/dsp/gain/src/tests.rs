use super::*;
use analyze_testkit::rigs::{self, same};
use analyze_testkit::signal::noise;

impl rigs::Unit for Gain {
    fn process(&mut self, x: &mut [f64]) {
        Gain::process(self, x);
    }
    fn process2(&mut self, l: &mut [f64], r: &mut [f64]) {
        Gain::process2(self, l, r);
    }
    fn gr_db(&self) -> f64 {
        0.0
    }
}

fn unit(rate: u32, on: bool, gain: f64) -> Gain {
    let mut u = Gain::new(f64::from(rate));
    u.set(&Settings { on, gain });
    u
}

#[test]
fn the_controls() {
    dsp_control::check(controls()).unwrap();
    assert_eq!(dsp_control::check_names("gain", controls()).unwrap(), [""; 0]);
    let mut s = Settings::default();
    for c in controls() {
        assert_eq!(s.get(c.id), Some(c.default), "{}", c.id);
        let v = c.clamp(f64::MAX);
        assert!(s.set_by_id(c.id, f64::MAX) && s.get(c.id) == Some(v), "{}", c.id);
    }
    assert!(!s.set_by_id("level", 1.0) && s.get("level").is_none());
}

#[test]
fn it_is_as_many_db_as_it_says() {
    let x = noise(4_096, 1.0, 1);
    // From the arithmetic: 20 dB is ten times, 40 a hundred, and -20 a tenth.
    for (db, times) in [(20.0, 10.0), (40.0, 100.0), (-20.0, 0.1)] {
        let mut y = x.clone();
        unit(48_000, true, db).process(&mut y);
        assert!(x.iter().zip(&y).all(|(x, y)| (y - times * x).abs() <= 1e-12 * times), "{db}");
    }
}

#[test]
fn out_or_at_0_db_it_is_the_input_to_the_bit() {
    let x = noise(4_096, 1.0, 1);
    for (on, db) in [(false, 12.0), (true, 0.0)] {
        let mut y = x.clone();
        unit(48_000, on, db).process(&mut y);
        assert!(same(&y, &x), "{on} {db}");
    }
}

#[test]
fn any_size_of_block_is_the_same() {
    let (l, r) = (noise(16_384, 1.0, 1), noise(16_384, 1.0, 2));
    let moves = [(true, -12.0), (true, 9.0), (false, 9.0), (true, -60.0)];
    let apply = |u: &mut Gain, at: usize| {
        if at.is_multiple_of(1024) {
            let (on, gain) = moves[at / 1024 % moves.len()];
            u.set(&Settings { on, gain });
        }
    };
    rigs::blocks(|| Gain::new(48_000.0), apply, &l, &r);
}

#[test]
fn its_facts_hold() {
    for (rate, db) in [(44_100, -60.0), (48_000, 6.0), (96_000, 40.0)] {
        assert_eq!(unit(rate, true, db).facts(), Facts::THROUGH);
        analyze_probe::facts_hold(|| unit(rate, true, db), rate).unwrap_or_else(|e| panic!("{rate}: {e}"));
    }
}

#[test]
fn a_held_key_glides() {
    for (id, path) in [("in", vec![0.0, 1.0]), ("gain", rigs::grid(controls(), "gain"))] {
        let at = |v| {
            let mut s = Settings { on: true, gain: 6.0 };
            assert!(s.set_by_id(id, v));
            s
        };
        rigs::held_key_between(
            || unit(48_000, true, 6.0),
            |u, v| u.set(&at(v)),
            |u, v| assert!(u.settled() && u.settings() == at(v), "{id}"),
            48_000,
            &path,
            &[],
            id,
        );
    }
}
