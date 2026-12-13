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
