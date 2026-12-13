use super::*;

#[test]
fn small_files_stay_visible_even_below_one_percent() {
    let total = 9024 * 1024;
    let disk = usage(Capacity {
        total,
        free: total - 32 * 1024,
    });
    assert_eq!(disk.amount, "32 KiB used of 8.8 MiB");
    assert_eq!(disk.remaining, "8.8 MiB available");
    assert_eq!(disk.percent, "<1% used");
    assert!(disk.fraction > 0.0 && disk.fraction < 0.01);
}

#[test]
fn capacity_distinguishes_empty_full_and_missing_measurements() {
    for (free, label) in [(0, "100% used"), (1, "99% used"), (4096, "0% used")] {
        let reading = usage(Capacity { free, total: 4096 });
        assert_eq!(reading.percent, label);
        assert_eq!(reading.fraction, (4096 - free) as f32 / 4096.0);
    }
    for invalid in [Capacity::default(), Capacity { free: 10, total: 9 }] {
        let reading = usage(invalid);
        assert_eq!(reading.amount, "Unavailable");
        assert!(reading.percent.is_empty());
    }
}
