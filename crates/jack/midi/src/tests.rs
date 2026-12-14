use crate::Clock;

#[test]
fn the_clock_counts_on_past_jacks_wrap_and_over_lost_periods() {
    let mut c = Clock::default();
    assert_eq!(c.at(u32::MAX - 511), 0);
    assert_eq!(c.at(0), 512, "wrapped");
    assert_eq!(c.at(512), 1024);
    assert_eq!(c.at(2048), 2560, "two periods lost");
}
