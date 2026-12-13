use mintley::os::status::BatteryReading;

#[cfg(feature = "trmnl-x")]
pub fn reading() -> BatteryReading {
    use crate::drivers::i2c::Device;
    use esp_idf_sys::EspError;
    use mintley::drivers::battery::from_voltage;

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

#[cfg(not(feature = "trmnl-x"))]
pub fn reading() -> BatteryReading {
    BatteryReading::default()
}
