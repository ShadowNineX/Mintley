use super::*;

#[test]
fn formats_the_local_day_in_twenty_four_hour_time() {
    assert_eq!(&time_digits(0), b"00:00");
    assert_eq!(&time_digits(9 * 60 + 5), b"09:05");
    assert_eq!(&time_digits(1439), b"23:59");
}
