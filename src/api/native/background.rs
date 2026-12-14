use super::status::BatteryReading;

/// System state exposed to built-in services by the OS.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServiceContext {
    pub awake: bool,
    pub wifi_online: bool,
    pub wifi_rssi: Option<i8>,
    pub battery: BatteryReading,
}

impl ServiceContext {
    pub fn allows_run(self, foreground: bool, background_enabled: bool, network: bool) -> bool {
        self.awake && (foreground || background_enabled) && (!network || self.wifi_online)
    }
}
