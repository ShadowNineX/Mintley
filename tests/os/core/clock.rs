use super::*;

#[test]
fn stockholm_changes_only_at_the_last_sunday_at_one_utc() {
    // 2026 transitions, including the repeated local hour in October.
    for (month, day, before, after) in [(3, 29, 60, 120), (10, 25, 120, 60)] {
        assert_eq!(stockholm_offset(month, day - 7, 0, 12), before);
        assert_eq!(stockholm_offset(month, day - 1, 6, 23), before);
        assert_eq!(stockholm_offset(month, day, 0, 0), before);
        assert_eq!(stockholm_offset(month, day, 0, 1), after);
        assert_eq!(stockholm_offset(month, day + 1, 1, 0), after);
    }
    assert_eq!(stockholm_offset(12, 13, 0, 14), 60);
    assert_eq!(stockholm_offset(7, 4, 6, 0), 120);
    assert_eq!(stockholm_offset(3, 30, 6, 23), 60);
    assert_eq!(stockholm_offset(3, 31, 0, 1), 120);
}

#[test]
fn a_cold_clock_or_corrupt_timestamp_is_unset() {
    assert!(!valid_time(0));
    assert!(valid_time(MIN_EPOCH_MS));
    assert!(valid_time(MAX_EPOCH_MS - 1));
    assert!(!valid_time(MAX_EPOCH_MS));
}
