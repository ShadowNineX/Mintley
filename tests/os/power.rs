use super::{Idle, ServicePower, ServiceWakes, SleepPlan, WakeJob};

#[test]
fn native_workers_share_sleep_and_reboot_barriers_with_the_guest_deadline() {
    let mut wakes = ServiceWakes::default();
    let local = wakes.register();
    let remote = wakes.register();
    let radio = WakeJob {
        at_ms: 100,
        network: true,
    };
    let offline = WakeJob {
        network: false,
        ..radio
    };
    let a = local.begin();
    let b = remote.begin();
    a.schedule(Some(offline));
    b.schedule(Some(radio));
    assert!(wakes.try_pause().is_none());
    drop(a);
    assert!(wakes.try_pause().is_none());
    drop(b);
    let guest = ServicePower {
        next: Some(offline),
        held: true,
    };
    assert_eq!(
        wakes.try_pause().unwrap().plan(guest),
        ServicePower {
            next: Some(radio),
            held: true
        }
    );
    remote.invalidate();
    assert_eq!(wakes.try_pause().unwrap().plan(guest), guest);
    let earlier = ServicePower {
        next: Some(WakeJob { at_ms: 90, ..radio }),
        held: false,
    };
    assert_eq!(wakes.try_pause().unwrap().plan(earlier), earlier);
}

#[test]
fn revoking_a_native_permission_during_io_prevents_a_stale_radio_wake() {
    let mut wakes = ServiceWakes::default();
    let worker = wakes.register();
    let radio = WakeJob {
        at_ms: 100,
        network: true,
    };
    let turn = worker.begin();
    worker.invalidate();
    turn.schedule(Some(radio));
    drop(turn);
    assert_eq!(
        wakes
            .try_pause()
            .unwrap()
            .plan(ServicePower::default())
            .next,
        None
    );
    worker.begin().schedule(Some(radio));
    assert_eq!(
        wakes
            .try_pause()
            .unwrap()
            .plan(ServicePower::default())
            .next,
        Some(radio)
    );
}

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

#[test]
fn holds_defer_automatic_sleep_but_not_explicit_sleep() {
    let idle = Idle::default();
    assert_eq!(
        idle.plan_with_holds(
            0,
            0,
            None,
            false,
            false,
            ServicePower {
                next: None,
                held: true
            }
        ),
        None
    );
    assert_eq!(
        idle.plan_with_holds(
            0,
            0,
            None,
            true,
            false,
            ServicePower {
                next: None,
                held: true
            }
        )
        .unwrap()
        .delay_ms,
        3_600_000
    );
}
