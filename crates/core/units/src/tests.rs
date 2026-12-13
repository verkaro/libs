use super::*;

#[test]
fn round_trips() {
    for db in [-120.0, -6.0, 0.0, 3.0, 24.0] {
        assert!((gain_to_db(db_to_gain(db)) - db).abs() < 1e-12, "{db}");
        assert!((power_to_db(db_to_power(db)) - db).abs() < 1e-12, "{db}");
    }
}

#[test]
fn a_gain_is_twenty_a_decade_and_a_power_ten() {
    assert_eq!(gain_to_db(10.0), 20.0);
    assert_eq!(power_to_db(10.0), 10.0);
    assert_eq!(db_to_gain(0.0), 1.0);
    assert!((db_to_gain(-6.0) - 0.501_187_233_627_272_2).abs() < 1e-15);
}

#[test]
fn zero_is_minus_infinity_unless_floored() {
    assert_eq!(gain_to_db(0.0), f64::NEG_INFINITY);
    assert_eq!(power_to_db(0.0), f64::NEG_INFINITY);
    assert_eq!(gain_to_db_floored(0.0), FLOOR_DB);
    assert_eq!(power_to_db_floored(0.0), FLOOR_DB);
    assert_eq!(gain_to_db_floored(-0.5), gain_to_db(0.5));
}

#[test]
fn the_floors_are_one_level() {
    assert_eq!(gain_to_db_floored(1e-20), power_to_db_floored(1e-40));
}
