use super::*;

#[test]
fn wall_clock_formats_midnight_noon_and_day_boundaries() {
    let twelve = TimeFormat { twelve_hour: true };
    for (minute, am_pm, standard) in [
        (0, "12:00 AM", "00:00"),
        (719, "11:59 AM", "11:59"),
        (720, "12:00 PM", "12:00"),
        (787, "01:07 PM", "13:07"),
        (1439, "11:59 PM", "23:59"),
    ] {
        assert_eq!(twelve.format(minute), am_pm);
        assert_eq!(TimeFormat::default().format(minute), standard);
    }
}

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
#[test]
fn calendar_uses_local_midnight_with_leap_and_year_boundaries() {
    use crate::status::DeviceStatus;
    let midnight = 1_709_164_800_000; // 2024-02-29 UTC
    let local = |time, offset| {
        DeviceStatus::at(time, offset, None, false)
            .local_day
            .and_then(week)
            .unwrap()
    };
    assert_eq!(local(midnight, -60).weekday, 2);
    let leap_day = local(midnight, 0);
    assert_eq!(leap_day.month, "February");
    assert_eq!(leap_day.weekday, 3);
    assert_eq!(leap_day.days, [26, 27, 28, 29, 1, 2, 3]);
    let new_year = local(1_735_689_600_000, 60);
    assert_eq!(new_year.month, "January");
    assert_eq!(new_year.days, [30, 31, 1, 2, 3, 4, 5]);
    assert_eq!(DeviceStatus::at(0, 0, None, false).local_day, None);
    assert!(week(u32::MAX).is_none());
}
