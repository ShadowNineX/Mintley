use super::*;

#[test]
fn voltage_curve_validates_readings_and_preserves_charge_plateaus() {
    for (mv, percent) in [
        (3000, 1),
        (3119, 1),
        (3120, 10),
        (3600, 50),
        (3606, 51),
        (3995, 83),
        (3996, 90),
        (4020, 95),
        (4056, 100),
        (4200, 100),
    ] {
        let reading = from_voltage(mv);
        assert_eq!(reading.percent, Some(percent));
        assert_eq!(reading.millivolts, Some(mv));
    }
    for mv in [0, 1999, 5001, 0xffff] {
        assert_eq!(from_voltage(mv).millivolts, None);
        assert_eq!(from_voltage(mv).percent, None);
    }
}
