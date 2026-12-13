use crate::status::BatteryReading;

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

/// Read sensors once on wake, on link transitions, and once a minute while awake.
/// A sleeping device keeps its previous readings without polling the hardware.
#[derive(Default)]
pub struct ServiceMonitor {
    context: ServiceContext,
    readings_due_ms: u64,
}

impl ServiceMonitor {
    pub fn update(
        &mut self,
        now_ms: u64,
        awake: bool,
        wifi_online: bool,
        read: impl FnOnce() -> (BatteryReading, Option<i8>),
    ) -> ServiceContext {
        let last = &mut self.context;
        if awake
            && (!last.awake || last.wifi_online != wifi_online || now_ms >= self.readings_due_ms)
        {
            (last.battery, last.wifi_rssi) = read();
            self.readings_due_ms = now_ms.saturating_add(60_000);
        }
        last.awake = awake;
        last.wifi_online = wifi_online;
        *last
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_on_wake_link_changes_and_deadlines_only() {
        let mut monitor = ServiceMonitor::default();
        let mut reads = 0;
        let mut sample = || {
            reads += 1;
            (BatteryReading::default(), Some(-60))
        };
        assert!(monitor.update(0, true, false, &mut sample).awake);
        monitor.update(1, true, true, &mut sample);
        monitor.update(60_000, true, true, &mut sample);
        monitor.update(60_001, true, true, &mut sample);
        let sleeping = monitor.update(130_000, false, false, &mut sample);
        assert!(!sleeping.allows_run(true, true, false));
        assert_eq!(sleeping.wifi_rssi, Some(-60));
        monitor.update(131_000, true, false, &mut sample);
        assert_eq!(reads, 4);
    }
}
