#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceStatus {
    pub minute: Option<u16>,
    pub battery: Option<u8>,
    pub wifi_bars: u8,
}

impl DeviceStatus {
    pub fn at(now_ms: u64, offset_minutes: i16, battery: Option<u8>, wifi: bool) -> Self {
        let minute = ((now_ms / 60_000) as i64 + i64::from(offset_minutes)).rem_euclid(1440);
        Self {
            minute: Some(minute as u16),
            battery: battery.filter(|&value| value <= 100),
            wifi_bars: if wifi { 3 } else { 0 },
        }
    }

    pub fn with_wifi_rssi(mut self, rssi: Option<i8>) -> Self {
        if self.wifi_bars > 0 {
            self.wifi_bars = match rssi {
                Some(..=-81) => 1,
                Some(-80..=-68) => 2,
                _ => 3,
            };
        }
        self
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatteryReading {
    pub percent: Option<u8>,
    pub millivolts: Option<u16>,
}
