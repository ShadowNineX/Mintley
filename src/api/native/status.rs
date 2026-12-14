#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceStatus {
    pub minute: Option<u16>,
    /// Local calendar day since the Unix epoch, absent until time is valid.
    pub local_day: Option<u32>,
    pub battery: Option<u8>,
    /// Zero means disconnected. A connected station without an RSSI has only a dot.
    pub wifi_bars: i8,
}

impl DeviceStatus {
    pub fn wifi_online(self) -> bool {
        self.wifi_bars != 0
    }

    pub fn at(now_ms: u64, offset_minutes: i16, battery: Option<u8>, wifi: bool) -> Self {
        let local = (now_ms / 60_000) as i64 + i64::from(offset_minutes);
        Self {
            minute: Some(local.rem_euclid(1440) as u16),
            local_day: super::clock::valid_time(now_ms).then(|| local.div_euclid(1440) as u32),
            battery: battery.filter(|&value| value <= 100),
            wifi_bars: if wifi { WIFI_UNKNOWN } else { 0 },
        }
    }

    pub fn with_wifi_rssi(mut self, rssi: Option<i8>) -> Self {
        if self.wifi_bars != 0 {
            self.wifi_bars = signal_bars(rssi);
        }
        self
    }
}

pub const WIFI_UNKNOWN: i8 = -1;

pub fn valid_rssi(value: &i8) -> bool {
    (-126..=-1).contains(value)
}

pub fn signal_bars(rssi: Option<i8>) -> i8 {
    match rssi.filter(valid_rssi) {
        Some(..=-81) => 1,
        Some(-80..=-68) => 2,
        Some(_) => 3,
        None => WIFI_UNKNOWN,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BatteryReading {
    pub percent: Option<u8>,
    pub millivolts: Option<u16>,
}
