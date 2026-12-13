use super::*;

#[test]
fn signal_sampling_follows_the_link_without_polling_the_battery_or_sleeping_radios() {
    let mut monitor = ServiceMonitor::default();
    let mut reads = 0;
    let mut sample = |now, awake, online, signal: Option<Option<i8>>| {
        monitor.update(
            now,
            awake,
            online,
            || {
                reads += 1;
                BatteryReading::default()
            },
            || signal.expect("unexpected signal poll"),
        )
    };
    assert_eq!(sample(0, true, false, None).wifi_rssi, None);
    assert_eq!(sample(1, true, true, Some(Some(-60))).wifi_rssi, Some(-60));
    assert_eq!(sample(10_000, true, true, None).wifi_rssi, Some(-60));
    assert_eq!(sample(10_001, true, true, Some(None)).wifi_rssi, None);
    assert_eq!(sample(13_001, true, true, Some(Some(0))).wifi_rssi, None);
    assert_eq!(
        sample(16_001, true, true, Some(Some(-83))).wifi_rssi,
        Some(-83)
    );
    assert_eq!(sample(16_002, true, false, None).wifi_rssi, None);
    assert_eq!(
        sample(16_003, true, true, Some(Some(-74))).wifi_rssi,
        Some(-74)
    );
    let sleeping = sample(70_000, false, true, None);
    assert!(!sleeping.allows_run(true, true, false));
    assert_eq!(sleeping.wifi_rssi, None);
    assert_eq!(
        sample(70_001, true, true, Some(Some(-90))).wifi_rssi,
        Some(-90)
    );
    sample(130_001, true, false, None);
    assert_eq!(reads, 3);
}
