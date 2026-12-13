use super::{Idle, SleepPlan, WakeJob};

fn delay(idle: &Idle, ms: u64, now: u64, timer: Option<u64>, explicit: bool) -> Option<u64> {
    idle.plan(ms, now, timer, explicit, true, None)
        .map(|p| p.delay_ms)
}

#[test]
fn sleep_is_bounded_by_the_next_useful_timer_or_clock_update() {
    let mut idle = Idle::default();
    idle.activity(100);
    assert_eq!(delay(&idle, 30_099, 60_123, None, false), None);
    assert_eq!(delay(&idle, 30_100, 60_123, None, false), Some(59_877));
    assert_eq!(
        delay(&idle, 30_100, 60_123, Some(65_000), false),
        Some(4_877)
    );
    assert_eq!(delay(&idle, 30_100, 60_123, Some(60_000), false), None);
    assert_eq!(delay(&idle, 30_100, 119_900, None, false), None);
}

#[test]
fn explicit_sleep_overrides_idle_until_new_input() {
    let mut idle = Idle::default();
    idle.activity(2_000);
    assert_eq!(delay(&idle, 2_001, 123, None, true), Some(59_877));
    idle.activity(50_000);
    assert_eq!(delay(&idle, 50_005, 123, None, false), None);
}

#[test]
fn fourteen_clock_wakes_do_not_restart_wifi_before_a_fifteen_minute_check_in() {
    let idle = Idle::default();
    let job = WakeJob {
        at_ms: 900_000,
        network: true,
    };
    for minute in 0..15 {
        let now = minute * 60_000;
        let plan = idle.plan(now, now, None, false, true, Some(job)).unwrap();
        assert_eq!(plan.delay_ms, 60_000);
        assert_eq!(plan.resume_wifi, minute == 14);
    }
    assert_eq!(
        idle.plan(0, 0, None, false, false, Some(job)),
        Some(SleepPlan {
            delay_ms: 900_000,
            resume_wifi: true
        })
    );
    assert_eq!(
        idle.plan(0, 0, Some(21_000), false, false, Some(job)),
        Some(SleepPlan {
            delay_ms: 21_000,
            resume_wifi: false
        })
    );
    assert_eq!(idle.plan(0, 900_000, None, false, false, Some(job)), None);
}

#[test]
fn offline_jobs_and_hidden_clocks_never_request_the_radio() {
    let mut idle = Idle::default();
    let local = WakeJob {
        at_ms: 145_000,
        network: false,
    };
    let plan = idle.plan(0, 0, None, false, false, Some(local)).unwrap();
    assert_eq!(
        plan,
        SleepPlan {
            delay_ms: 145_000,
            resume_wifi: false
        }
    );
    assert_eq!(
        idle.plan(0, 0, None, false, false, None),
        Some(SleepPlan {
            delay_ms: 3_600_000,
            resume_wifi: false
        })
    );
    idle.defer(1_000);
    assert!(idle.plan(1_999, 0, None, false, true, None).is_none());
    assert!(idle.plan(2_000, 0, None, false, true, None).is_some());
}
