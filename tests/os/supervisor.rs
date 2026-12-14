use super::*;

fn key(n: u8) -> Key {
    Key {
        app: [n; 32],
        service: 1,
    }
}
fn policy() -> Policy {
    Policy {
        declared: u16::MAX,
        while_open: 0,
        always: u16::MAX,
        foreground: false,
    }
}
fn work(at_ms: u64, interval_ms: Option<u64>, network: bool) -> Work {
    Work {
        at_ms,
        interval_ms,
        required: if network { INTERNET } else { 0 },
        network,
        timeout_ms: 100,
    }
}
fn dispatch<const N: usize>(s: &mut Supervisor<N>, now: u64) -> (Key, u64) {
    match s.poll(now).unwrap() {
        Action::Dispatch { key, token } => (key, token),
        _ => panic!("expected dispatch"),
    }
}
#[test]
fn persisted_grants_control_holds_and_grouped_radio_wakes_independently() {
    use crate::{
        permissions::{Access, Choice, Grants, Scope},
        power::{Idle, ServicePower, SleepPlan},
        preferences::Record,
    };
    use Permission::*;

    let logger = key(1);
    let upload = Key {
        service: 2,
        ..logger
    };
    let local = Key {
        service: 3,
        ..logger
    };
    let declared = Permission::ALL.iter().fold(0, |mask, p| mask | p.bit());
    let mut grants = Grants::new(logger.app, declared);
    for (permission, scope) in [
        (Bluetooth, Scope::Peer([3; 6])),
        (SharedStorage, Scope::Documents),
        (Notifications, Scope::App),
        (DeviceInformation, Scope::Battery),
        (BackgroundExecution, Scope::App),
        (PreventSleep, Scope::App),
        (Internet, Scope::App),
        (LocalNetwork, Scope::App),
    ] {
        assert!(grants.choose(permission, scope, Choice::Always));
    }
    let mut saved = Vec::new();
    grants.encode(&mut saved);
    let mut grants = Grants::decode(&saved).unwrap();
    assert_eq!(
        grants.access(Bluetooth, Scope::Peer([4; 6]), false),
        Access::Deferred
    );
    assert_eq!(
        grants.access(SharedStorage, Scope::Downloads, false),
        Access::Deferred
    );

    let mut services = Supervisor::<3>::new();
    let mut log = work(0, None, false);
    log.required =
        Bluetooth.bit() | SharedStorage.bit() | DeviceInformation.bit() | Notifications.bit();
    services
        .register(logger, ServiceKind::Ongoing, log, grants.policy(false))
        .unwrap();
    for (job, permission) in [(upload, Internet), (local, LocalNetwork)] {
        let mut sync = work(10_000, Some(60_000), true);
        sync.required = permission.bit();
        services
            .register(job, ServiceKind::Scheduled, sync, grants.policy(false))
            .unwrap();
    }
    let (active, token) = dispatch(&mut services, 0);
    assert_eq!(active, logger);
    assert!(services.complete(logger, token, 0, true));
    assert!(services.hold(logger, 0, 60_000));
    let plan = |services: &Supervisor<3>| {
        Idle::default().plan_with_holds(
            1000,
            1000,
            Some(10_000),
            false,
            false,
            ServicePower {
                next: services.next_wake(1000),
                held: services.blocks_sleep(1000),
            },
        )
    };
    assert_eq!(plan(&services), None);

    // The local timer shares the network jobs' deadline. Revoking the hold
    // allows standby, while either remaining job still needs the radio.
    for (permission, radio) in [
        (PreventSleep, true),
        (Internet, true),
        (LocalNetwork, false),
    ] {
        assert!(grants.choose(permission, Scope::App, Choice::WhileOpen));
        services.set_policy(logger.app, grants.policy(false));
        assert!(services.running(logger));
        assert!(!services.hold(logger, 1000, 60_000));
        assert_eq!(
            plan(&services),
            Some(SleepPlan {
                delay_ms: 9000,
                resume_wifi: radio
            })
        );
    }
    assert!(grants.choose(BackgroundExecution, Scope::App, Choice::Deny));
    services.set_policy(logger.app, grants.policy(false));
    assert_eq!(services.poll(1000), Some(Action::Cleanup { key: logger }));
    assert!(!services.complete(logger, token, 1000, true));
    assert_eq!(services.next_wake(1000), None);
    assert_eq!(services.poll(10_000), None);
}

#[test]
fn idle_schedules_can_be_stopped_and_completed_work_can_be_reclaimed() {
    let mut s = Supervisor::<1>::new();
    s.register(
        key(1),
        ServiceKind::Scheduled,
        work(0, Some(60_000), false),
        policy(),
    )
    .unwrap();
    let (scheduled, token) = dispatch(&mut s, 0);
    assert!(s.complete(scheduled, token, 5, true));
    assert!(!s.running(scheduled));
    assert!(s.registered(scheduled));
    assert!(s.stop(scheduled));
    assert!(!s.registered(scheduled));
    assert!(s.remove(scheduled));
    s.register(key(2), ServiceKind::Short, work(6, None, false), policy())
        .unwrap();
    let (short, token) = dispatch(&mut s, 6);
    assert!(s.complete(short, token, 7, true));
    assert!(!s.registered(short));
    assert!(s.remove(short));
}

#[test]
fn missing_resource_can_only_reach_consent_on_owner_return_without_a_radio_wake() {
    let mut s = Supervisor::<1>::new();
    let grant = Policy {
        always: BACKGROUND,
        ..policy()
    };
    s.register(key(1), ServiceKind::Short, work(50, None, true), grant)
        .unwrap();
    assert_eq!(s.next_wake(100), None);
    assert_eq!(s.poll_with_owner(49, true, |_| true), None);
    assert_eq!(s.poll(100), None);
    assert_eq!(s.poll_with_owner(100, true, |k| k == key(2)), None);
    assert_eq!(s.poll_with_owner(100, false, |k| k == key(1)), None);
    assert!(matches!(
        s.poll_with_owner(100, true, |k| k == key(1)),
        Some(Action::Dispatch { .. })
    ));
    assert_eq!(s.next_wake(100), None);
    s.set_policy(key(1).app, Policy { always: 0, ..grant });
    assert_eq!(s.poll(101), Some(Action::Cleanup { key: key(1) }));
    assert_eq!(s.poll_with_owner(102, true, |_| true), None);
}

#[test]
fn network_startup_defers_dispatch_without_starting_the_job_deadline() {
    let mut s = Supervisor::<2>::new();
    let network = key(1);
    let local = key(2);
    s.register(network, ServiceKind::Short, work(100, None, true), policy())
        .unwrap();
    s.register(local, ServiceKind::Short, work(100, None, false), policy())
        .unwrap();

    let Some(Action::Dispatch { key, token }) = s.poll_with_owner(100, false, |_| false) else {
        panic!("local work should dispatch during reconnect");
    };
    assert_eq!(key, local);
    assert!(s.complete(local, token, 100, true));

    // The reconnect can outlast the job's execution timeout. It has not run yet.
    assert_eq!(s.poll_with_owner(250, false, |_| false), None);
    assert!(!s.running(network));
    assert_eq!(
        s.next_wake(250),
        Some(WakeJob {
            at_ms: 250,
            network: true,
        })
    );
    let Some(Action::Dispatch { key, token }) = s.poll_with_owner(300, true, |_| false) else {
        panic!("due network work should dispatch once the link is ready");
    };
    assert_eq!(key, network);
    assert_eq!(
        s.next_wake(300),
        Some(WakeJob {
            at_ms: 400,
            network: false,
        })
    );
    assert_eq!(s.poll_with_owner(399, false, |_| false), None);
    assert_eq!(
        s.poll_with_owner(400, false, |_| false),
        Some(Action::Cleanup { key: network })
    );
    assert!(!s.complete(network, token, 400, true));
}

#[test]
fn eligibility_and_coalesced_radio_wakes() {
    let mut s = Supervisor::<3>::new();
    s.register(
        key(1),
        ServiceKind::Scheduled,
        work(100, Some(1000), false),
        policy(),
    )
    .unwrap();
    s.register(
        key(2),
        ServiceKind::Scheduled,
        work(100, Some(1000), true),
        policy(),
    )
    .unwrap();
    let mut denied = policy();
    denied.always = 0;
    s.register(
        key(3),
        ServiceKind::Scheduled,
        work(1, Some(1000), true),
        denied,
    )
    .unwrap();
    assert_eq!(
        s.next_wake(0),
        Some(WakeJob {
            at_ms: 100,
            network: true
        })
    );
    let (a, t) = dispatch(&mut s, 100);
    assert!(s.complete(a, t, 100, true));
    assert_eq!(
        s.next_wake(100),
        Some(WakeJob {
            at_ms: 100,
            network: true
        })
    );
    let (b, t) = dispatch(&mut s, 100);
    assert!(s.complete(b, t, 100, true));
    assert_eq!(
        s.next_wake(100),
        Some(WakeJob {
            at_ms: 1100,
            network: true
        })
    );
    assert!(s.poll(100).is_none());
}
#[test]
fn foreground_grant_does_not_authorize_background_and_revocation_cleans_up() {
    let mut s = Supervisor::<1>::new();
    let p = Policy {
        declared: BACKGROUND | INTERNET,
        while_open: INTERNET,
        always: 0,
        foreground: true,
    };
    s.register(key(1), ServiceKind::Ongoing, work(0, None, true), p)
        .unwrap();
    let (k, t) = dispatch(&mut s, 0);
    assert!(s.complete(k, t, 0, true));
    s.set_policy(
        k.app,
        Policy {
            foreground: false,
            ..p
        },
    );
    assert_eq!(
        s.poll_with_owner(1, false, |_| false),
        Some(Action::Cleanup { key: k })
    );
    assert!(!s.complete(k, t, 1, true));
    assert_eq!(s.next_wake(1), None);
    s.set_policy(k.app, p);
    assert_eq!(dispatch(&mut s, 2).0, k);
}
#[test]
fn bounded_holds_overlap_expire_and_stop_releases() {
    let mut s = Supervisor::<2>::new();
    for i in 1..=2 {
        s.register(key(i), ServiceKind::Ongoing, work(0, None, false), policy())
            .unwrap();
        let (k, t) = dispatch(&mut s, 0);
        assert!(!s.hold(k, 0, 50));
        assert!(s.complete(k, t, 0, true));
        assert!(s.hold(k, 0, u64::from(i) * 50));
    }
    assert!(!s.hold(key(1), 0, 300_001));
    assert!(s.blocks_sleep(50));
    assert!(s.stop(key(2)));
    assert_eq!(s.poll(50), Some(Action::Cleanup { key: key(2) }));
    assert!(!s.blocks_sleep(50));
    assert!(!s.complete(key(2), 2, 50, true));
    assert!(s.remove(key(2)));
}
#[test]
fn retries_are_bounded_and_missed_intervals_coalesce() {
    let mut s = Supervisor::<1>::new();
    s.register(
        key(1),
        ServiceKind::Scheduled,
        work(0, Some(10_000), false),
        policy(),
    )
    .unwrap();
    let mut now = 0;
    for delay in [1000, 2000, 4000, 10_000] {
        let (k, t) = dispatch(&mut s, now);
        assert!(s.complete(k, t, now, false));
        assert_eq!(s.poll(now), Some(Action::Cleanup { key: k }));
        assert_eq!(s.next_wake(now).unwrap().at_ms, now + delay);
        assert!(s.poll(now).is_none());
        now += delay;
    }
    let (k, t) = dispatch(&mut s, 100_000);
    assert!(s.complete(k, t, 100_000, true));
    assert_eq!(s.next_wake(100_000).unwrap().at_ms, 110_000);
}
#[test]
fn timed_out_start_cleans_up_and_rejects_stale_completion() {
    let mut s = Supervisor::<1>::new();
    s.register(key(1), ServiceKind::Ongoing, work(0, None, false), policy())
        .unwrap();
    let (k, t) = dispatch(&mut s, 0);
    assert_eq!(s.next_wake(0).unwrap().at_ms, 100);
    assert_eq!(s.poll(100), Some(Action::Cleanup { key: k }));
    assert!(!s.complete(k, t, 100, true));
    assert_eq!(s.next_wake(100).unwrap().at_ms, 1100);
}

#[test]
fn clock_rebase_and_reschedule_preserve_user_stop() {
    let mut s = Supervisor::<1>::new();
    s.register(
        key(1),
        ServiceKind::Short,
        work(2_000, None, false),
        policy(),
    )
    .unwrap();
    s.rebase_clock(1_000, 10_000);
    assert_eq!(s.next_wake(10_000).unwrap().at_ms, 11_000);
    let (k, t) = dispatch(&mut s, 11_000);
    s.rebase_clock(11_050, 2_000);
    assert_eq!(s.next_wake(2_000).unwrap().at_ms, 2_050);
    assert!(s.complete(k, t, 2_020, true));
    assert!(s.reschedule(k, 3_000));
    assert!(s.stop(k));
    assert!(!s.reschedule(k, 4_000));
    assert_eq!(s.next_wake(3_000), None);
}

#[test]
fn validation_requires_bounded_work_and_network_declaration() {
    let mut s = Supervisor::<1>::new();
    let mut w = work(0, None, true);
    w.required = 0;
    assert_eq!(
        s.register(key(1), ServiceKind::Short, w, policy()),
        Err(Error::Invalid)
    );
    w.required = INTERNET;
    w.timeout_ms = 300_001;
    assert_eq!(
        s.register(key(1), ServiceKind::Short, w, policy()),
        Err(Error::Invalid)
    );
    w.timeout_ms = 100;
    w.interval_ms = Some(999);
    assert_eq!(
        s.register(key(1), ServiceKind::Scheduled, w, policy()),
        Err(Error::Invalid)
    );
}

#[test]
fn ongoing_repeated_crashes_do_not_restart_forever() {
    let mut s = Supervisor::<1>::new();
    s.register(key(1), ServiceKind::Ongoing, work(0, None, false), policy())
        .unwrap();
    let mut now = 0;
    for delay in [Some(1000), Some(2000), Some(4000), None] {
        let (k, t) = dispatch(&mut s, now);
        assert!(s.complete(k, t, now, true));
        assert!(s.complete(k, t, now, false));
        assert_eq!(s.poll(now), Some(Action::Cleanup { key: k }));
        assert_eq!(s.next_wake(now).map(|w| w.at_ms), delay.map(|d| now + d));
        if let Some(d) = delay {
            now += d;
        }
    }
}

#[test]
fn release_hold_and_explicit_sleep_clear_holds_and_invalidate_old_turns() {
    let mut s = Supervisor::<1>::new();
    s.register(key(1), ServiceKind::Ongoing, work(0, None, false), policy())
        .unwrap();
    let (k, token) = dispatch(&mut s, 0);
    assert!(s.complete(k, token, 0, true));
    assert!(s.hold(k, 0, 100));
    assert!(s.release_hold(k));
    assert!(!s.blocks_sleep(1));
    assert!(s.hold(k, 1, 100));
    s.pause_all();
    assert!(!s.blocks_sleep(2));
    assert!(!s.complete(k, token, 2, true));
    assert_eq!(dispatch(&mut s, 2).0, k);
}

#[test]
fn running_only_reports_active_service_and_hold_requires_started_ongoing() {
    let mut s = Supervisor::<1>::new();
    s.register(key(1), ServiceKind::Ongoing, work(0, None, false), policy())
        .unwrap();
    assert!(!s.running(key(1)));
    let (k, token) = dispatch(&mut s, 0);
    assert!(s.running(k));
    assert!(!s.hold(k, 0, 1));
    assert!(s.complete(k, token, 0, true));
    assert!(s.hold(k, 0, 1));
    assert!(s.stop(k));
    assert!(!s.running(k));
    assert!(!s.blocks_sleep(0));
}

#[test]
fn while_open_hold_requires_visible_owner_and_never_revives() {
    let mut s = Supervisor::<2>::new();
    let foreground = Policy {
        always: BACKGROUND,
        while_open: PREVENT_SLEEP,
        ..policy()
    };
    s.register(
        key(1),
        ServiceKind::Ongoing,
        work(0, None, false),
        foreground,
    )
    .unwrap();
    s.register(key(2), ServiceKind::Ongoing, work(0, None, false), policy())
        .unwrap();
    for _ in 0..2 {
        let (k, token) = dispatch(&mut s, 0);
        assert!(s.complete(k, token, 0, true));
    }
    assert!(!s.hold(key(1), 0, 100));
    assert!(!s.hold_for_owner(key(1), 0, 100, Some(key(2).app)));
    assert!(s.hold_for_owner(key(1), 0, 100, Some(key(1).app)));
    assert!(s.hold(key(2), 0, 200));
    s.owner_changed(Some(key(1).app));
    assert!(s.blocks_sleep(99));
    s.owner_changed(None);
    assert!(s.blocks_sleep(100)); // The Always hold remains.
    assert!(!s.blocks_sleep(200));
    assert!(s.release_hold(key(2)));
    s.owner_changed(Some(key(1).app));
    assert!(!s.blocks_sleep(1)); // A return does not restore the old hold.
    assert!(s.hold_for_owner(key(1), 200, 30, Some(key(1).app)));
    assert!(s.blocks_sleep(229));
    assert!(!s.blocks_sleep(230));
    assert!(s.hold_for_owner(key(1), 230, 30, Some(key(1).app)));
    s.owner_changed(Some(key(2).app));
    assert!(!s.blocks_sleep(231));
}

#[test]
fn visible_hold_keeps_background_and_resource_authorization_strict() {
    let mut s = Supervisor::<1>::new();
    let foreground = Policy {
        always: BACKGROUND,
        while_open: PREVENT_SLEEP,
        ..policy()
    };
    s.register(
        key(1),
        ServiceKind::Ongoing,
        work(0, None, false),
        foreground,
    )
    .unwrap();
    let (k, token) = dispatch(&mut s, 0);
    assert!(!s.hold_for_owner(k, 0, 10, Some(k.app))); // start incomplete
    assert!(s.complete(k, token, 0, true));
    assert!(!s.hold_for_owner(k, 0, 300_001, Some(k.app)));
    assert!(s.hold_for_owner(k, 0, 100, Some(k.app)));
    s.set_policy(
        k.app,
        Policy {
            while_open: 0,
            ..foreground
        },
    );
    assert!(!s.blocks_sleep(1));
    assert!(!s.hold_for_owner(k, 1, 100, Some(k.app)));
    s.set_policy(
        k.app,
        Policy {
            always: 0,
            ..foreground
        },
    );
    assert!(!s.hold_for_owner(k, 1, 100, Some(k.app)));
    assert_eq!(s.poll(1), Some(Action::Cleanup { key: k }));

    let mut required = Supervisor::<1>::new();
    let mut w = work(0, None, true);
    w.required = INTERNET;
    let p = Policy {
        always: BACKGROUND,
        while_open: PREVENT_SLEEP | INTERNET,
        ..policy()
    };
    required.register(k, ServiceKind::Ongoing, w, p).unwrap();
    assert_eq!(required.poll(0), None);
    assert_eq!(required.next_wake(0), None);
    assert!(!required.hold_for_owner(k, 0, 100, Some(k.app)));
}
