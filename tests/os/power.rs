use super::Idle;

#[test]
fn sleep_is_bounded_by_the_next_useful_timer_or_clock_update() {
    let mut idle = Idle::default();
    idle.activity(100);
    assert_eq!(idle.sleep_ms(30_099, 60_123, None, false), None);
    assert_eq!(idle.sleep_ms(30_100, 60_123, None, false), Some(59_877));
    assert_eq!(
        idle.sleep_ms(30_100, 60_123, Some(65_000), false),
        Some(4_877)
    );
    assert_eq!(idle.sleep_ms(30_100, 60_123, Some(60_000), false), None);
    assert_eq!(idle.sleep_ms(30_100, 119_900, None, false), None);
}

#[test]
fn explicit_sleep_overrides_idle_until_new_input() {
    let mut idle = Idle::default();
    idle.activity(2_000);
    assert_eq!(idle.sleep_ms(2_001, 123, None, true), Some(59_877));
    idle.activity(50_000);
    assert_eq!(idle.sleep_ms(50_005, 123, None, false), None);
}
