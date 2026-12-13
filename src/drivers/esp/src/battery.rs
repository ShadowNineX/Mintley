use mintley_core::status::BatteryReading;

#[cfg(feature = "trmnl-x-gauge")]
pub fn reading() -> BatteryReading {
    use crate::i2c::Device;
    use esp_idf_sys::EspError;

    fn sample() -> Result<BatteryReading, EspError> {
        let gauge = Device::open(0x55)?;
        let flags = u16::from_le_bytes(gauge.read(0x06)?);
        if flags == u16::MAX || flags & (1 << 3) == 0 {
            return Ok(BatteryReading::default());
        }
        Ok(from_voltage(u16::from_le_bytes(gauge.read(0x04)?)))
    }

    sample().unwrap_or_default()
}

// TRMNL X v1.8.18 builds with BYPASS_BQ27427_SOC. Apply its voltage curve
// in mV, without writing calibration or pack parameters to the gauge.
#[cfg(any(feature = "trmnl-x-gauge", test))]
fn from_voltage(mv: u16) -> BatteryReading {
    let percent = match mv {
        4056..=5000 => 100,
        4020..=4055 => 95,
        3996..=4019 => 90,
        3120..=3995 => ((mv - 3000 + 6) / 12) as u8,
        2000..=3119 => 1,
        _ => return BatteryReading::default(),
    };
    BatteryReading {
        percent: Some(percent),
        millivolts: Some(mv),
    }
}

#[cfg(not(feature = "trmnl-x-gauge"))]
pub fn reading() -> BatteryReading {
    BatteryReading::default()
}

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
