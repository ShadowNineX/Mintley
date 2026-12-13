use crate::os::status::{BatteryReading, valid_rssi};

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

/// Only sample while awake. A busy C5 can miss a reading during a transfer.
/// Retry that measurement soon without waking either radio or the fuel gauge.
#[derive(Default)]
pub struct ServiceMonitor {
    context: ServiceContext,
    battery_due_ms: u64,
    signal_due_ms: u64,
}

impl ServiceMonitor {
    pub fn update(
        &mut self,
        now_ms: u64,
        awake: bool,
        wifi_online: bool,
        read_battery: impl FnOnce() -> BatteryReading,
        read_signal: impl FnOnce() -> Option<i8>,
    ) -> ServiceContext {
        let last = &mut self.context;
        if awake && (!last.awake || now_ms >= self.battery_due_ms) {
            last.battery = read_battery();
            self.battery_due_ms = now_ms.saturating_add(60_000);
        }
        if !awake || !wifi_online {
            last.wifi_rssi = None;
        } else if !last.awake || !last.wifi_online || now_ms >= self.signal_due_ms {
            last.wifi_rssi = read_signal().filter(valid_rssi);
            let delay = if last.wifi_rssi.is_some() {
                10_000
            } else {
                3_000
            };
            self.signal_due_ms = now_ms.saturating_add(delay);
        }
        last.awake = awake;
        last.wifi_online = wifi_online;
        *last
    }
}

#[cfg(test)]
#[path = "../../tests/os/core/background.rs"]
mod tests;
