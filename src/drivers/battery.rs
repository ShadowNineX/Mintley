use crate::os::status::BatteryReading;

// TRMNL X v1.8.18 builds with BYPASS_BQ27427_SOC. Apply its voltage curve
// in mV, without writing calibration or pack parameters to the gauge.
pub fn from_voltage(mv: u16) -> BatteryReading {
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

#[cfg(test)]
#[path = "../../tests/drivers/esp/battery.rs"]
mod tests;
