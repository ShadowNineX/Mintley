use super::*;
use mintley_api::native::{
    navigation::NavigationInput::{self as Input, *},
    preferences::Record,
};

const DAY: u64 = 1_797_120_000_000;
const LEFT: Input = Move(-1);
const RIGHT: Input = Move(1);

fn tick(clock: &mut Clock, ms: u64) -> bool {
    clock.tick(
        DAY + ms,
        Duration::from_millis(ms),
        DeviceStatus::at(DAY + ms, 0, None, false),
    )
}

fn keys(clock: &mut Clock, inputs: &[Input]) {
    for &key in inputs {
        assert!(clock.input(key));
    }
}

fn ten_seconds() -> Clock {
    let mut c = Clock::default();
    tick(&mut c, 0);
    keys(&mut c, &[RIGHT, RIGHT, Select, LEFT, LEFT, Select]);
    assert_eq!(c.view().digits, "00:00:10");
    c
}

#[test]
fn the_clock_obeys_local_time_and_wraps_world_zones() {
    let mut c = Clock::default();
    assert_eq!(c.view().digits, "--:--");
    c.tick(DAY, Duration::ZERO, DeviceStatus::at(DAY, -60, None, false));
    assert_eq!(c.view().digits, "23:00");
    assert_eq!(c.view().rows[1], ("Kolkata".into(), "05:30".into()));
    keys(&mut c, &[Select, LEFT, Select]);
    assert_eq!(c.view().rows[0], ("Honolulu".into(), "14:00".into()));
    assert!(c.take_save().is_some());
    assert!(!c.input(Back));
}

#[test]
fn timer_pause_extend_resume_and_reset_do_not_write_per_second() {
    let mut c = ten_seconds();
    assert_eq!(c.deadline(), Some(DAY + 10_000));
    assert!(c.take_save().is_some());
    assert!(!tick(&mut c, 650));
    assert!(tick(&mut c, 1300));
    assert_eq!(c.take_save(), None);
    keys(&mut c, &[Select, RIGHT]);
    assert_eq!(c.deadline(), None);
    let saved = c.take_save().unwrap();
    c.restore(saved);
    tick(&mut c, 3000);
    keys(&mut c, &[RIGHT, RIGHT, Select, Select]);
    assert_eq!(c.deadline(), Some(DAY + 71_700));
    keys(&mut c, &[LEFT]);
    assert_eq!(c.deadline(), None);
    assert!(!c.running());
}

#[test]
fn custom_fields_wrap_independently_and_reject_zero() {
    let mut c = Clock::default();
    tick(&mut c, 0);
    keys(
        &mut c,
        &[RIGHT, RIGHT, Select, LEFT, LEFT, LEFT, Select, LEFT],
    );
    assert_eq!(c.view().digits, "23:05:00");
    keys(
        &mut c,
        &[RIGHT, Select, LEFT, LEFT, LEFT, LEFT, LEFT, Select, Select],
    );
    assert_eq!(c.view().digits, "00:00:00");
    assert_eq!(c.deadline(), None);
    keys(&mut c, &[Group(1), LEFT, Select]);
    assert_eq!(c.deadline(), Some(DAY + 9000));
}

#[test]
fn reboot_waits_for_sync_and_recovers_expired_timer_and_snooze() {
    let mut c = ten_seconds();
    let saved = c.take_save().unwrap();
    c.restore(saved);
    c.tick(0, Duration::ZERO, DeviceStatus::default());
    assert!(!c.alert());
    assert_eq!(c.deadline(), None);
    tick(&mut c, 15_000);
    assert!(c.alert());
    let saved = c.take_save().unwrap();
    c.restore(saved);
    tick(&mut c, 16_000);
    assert!(c.alert());
    c.answer(true);
    let saved = c.take_save().unwrap();
    c.restore(saved);
    tick(&mut c, 17_000);
    assert_eq!(c.deadline(), Some(DAY + 316_000));
    assert!(!c.alert());
    tick(&mut c, 316_000);
    assert!(c.alert());
    c.answer(false);
    assert!(!c.alert());
    assert_eq!(c.deadline(), None);
}

#[test]
fn offline_timer_and_stopwatch_use_elapsed_time_across_wall_time_steps() {
    let mut c = Clock::default();
    keys(
        &mut c,
        &[
            RIGHT, RIGHT, Select, LEFT, LEFT, Select, Back, RIGHT, Select, Select,
        ],
    );
    assert_eq!(c.deadline(), Some(10_000));
    c.tick(
        DAY,
        Duration::from_millis(2100),
        DeviceStatus::at(DAY, 0, None, false),
    );
    assert_eq!(c.deadline(), Some(DAY + 7900));
    keys(&mut c, &[RIGHT]);
    assert_eq!(c.view().rows[0].1, "00:00:02.10");
    c.tick(
        DAY + 60_000,
        Duration::from_secs(3),
        DeviceStatus::at(DAY + 60_000, 0, None, false),
    );
    assert!(!c.alert());
    assert_eq!(c.deadline(), Some(DAY + 67_000));
    keys(&mut c, &[Select]);
    tick(&mut c, 10000);
    assert!(c.alert());
    c.answer(false);
    assert_eq!(c.view().digits, "00:00:03");
    keys(&mut c, &[LEFT]);
    assert_eq!(c.view().digits, "00:00:00");
}

#[test]
fn daily_alarm_edit_snooze_and_fall_back_fire_once_per_day() {
    let mut c = Clock::default();
    tick(&mut c, 420 * MINUTE);
    keys(&mut c, &[RIGHT, Select, Select, RIGHT, Select]);
    assert_eq!(c.deadline(), Some(DAY + 421 * MINUTE));
    tick(&mut c, 421 * MINUTE);
    assert!(c.alert());
    assert_eq!(c.view().digits, "07:01");
    c.answer(true);
    assert_eq!(c.deadline(), Some(DAY + 426 * MINUTE));
    tick(&mut c, 426 * MINUTE);
    c.answer(false);
    let saved = c.take_save().unwrap();
    c.restore(saved);
    tick(&mut c, 421 * MINUTE);
    assert!(!c.alert());
    tick(&mut c, (1440 + 421) * MINUTE);
    assert!(c.alert());
    c.answer(false);
    keys(&mut c, &[RIGHT, Delete]);
    assert_eq!(c.deadline(), None);
}

#[test]
fn a_new_completion_cannot_steal_a_visible_alerts_answer() {
    let mut c = Clock::default();
    tick(&mut c, 420 * MINUTE - 5000);
    keys(&mut c, &[RIGHT, Delete, RIGHT, Select, LEFT, LEFT, Select]);
    tick(&mut c, 420 * MINUTE);
    assert_eq!(c.view().title, "Alarm");
    tick(&mut c, 420 * MINUTE + 5000);
    assert_eq!(c.view().title, "Alarm");
    c.answer(true);
    assert_eq!(c.view().title, "Time’s up");
    c.answer(false);
    assert!(!c.alert());
    assert_eq!(c.deadline(), Some(DAY + 425 * MINUTE + 5000));
}

#[test]
fn storage_is_bounded_canonical_and_rejects_bad_fields() {
    let mut c = ten_seconds();
    let state = c.take_save().unwrap();
    let mut bytes = Vec::new();
    state.encode(&mut bytes);
    assert!(bytes.len() <= State::MAX_BYTES);
    assert_eq!(State::decode(&bytes), Some(state));
    let text = state.encode_text();
    for invalid in [
        text.replace(",420,", ",1440,"),
        text.replacen("1,0,", "1,8,", 1),
        text.replacen(",10,0,", ",10,1,", 1),
        text.clone() + ",",
        text.replace(",10,", ",0,"),
    ] {
        assert_eq!(State::parse(&invalid), None);
    }
    assert_eq!(State::decode(&[0xFF; 129]), None);
}

#[test]
fn direct_alarm_keyboard_validates_each_field_and_saves_only_on_confirmation() {
    let mut c = Clock::default();
    tick(&mut c, 0);
    keys(
        &mut c,
        &[
            RIGHT,
            Page(1),
            Select,
            Character('2'),
            Character('9'),
            Select,
        ],
    );
    assert!(c.editing_alarm());
    assert_eq!(c.view().digits, "2-:00");
    assert_eq!(c.take_save(), None);
    keys(
        &mut c,
        &[
            Character('3'),
            Character(':'),
            Character('5'),
            Character('9'),
        ],
    );
    assert_eq!(c.view().digits, "23:59");
    assert_eq!(c.take_save(), None);
    keys(&mut c, &[Select]);
    assert!(!c.editing_alarm());
    let saved = c.take_save().unwrap();
    assert_eq!(saved.alarms[1].minute, 1439);
    assert!(saved.alarms[1].enabled);
    keys(
        &mut c,
        &[
            Select,
            Character('0'),
            Character('0'),
            Character('0'),
            Character('0'),
            Select,
        ],
    );
    assert_eq!(c.view().digits, "00:00");
    tick(&mut c, 100);
    assert!(
        !c.alert(),
        "saving the current minute should schedule tomorrow"
    );
    tick(&mut c, 1440 * MINUTE);
    assert!(c.alert());
}

#[test]
fn twelve_hour_format_applies_to_local_world_and_alarm_views() {
    let mut c = Clock::default();
    c.set_format(mintley_api::native::clock::TimeFormat { twelve_hour: true });
    tick(&mut c, 0);
    assert_eq!(c.view().digits, "12:00 AM");
    assert_eq!(c.view().rows[0], ("UTC".into(), "12:00 AM".into()));
    assert_eq!(c.view().rows[1], ("Kolkata".into(), "05:30 AM".into()));
    tick(&mut c, 720 * MINUTE);
    assert_eq!(c.view().digits, "12:00 PM");
    keys(&mut c, &[RIGHT]);
    assert_eq!(c.view().digits, "07:00 AM");
    assert_eq!(c.view().rows[1].1, "08:00 AM");
    c.state.pending = 1 << 1;
    assert_eq!(c.view().digits, "07:00 AM");
    c.state.pending = 0;
    c.set_format(mintley_api::native::clock::TimeFormat { twelve_hour: false });
    assert_eq!(c.view().digits, "07:00");
}

#[test]
fn twelve_hour_keyboard_rejects_zero_and_saves_noon_and_midnight() {
    let mut c = Clock::default();
    c.set_format(mintley_api::native::clock::TimeFormat { twelve_hour: true });
    keys(&mut c, &[RIGHT, Select, Character('0'), Character('0')]);
    assert_eq!(c.view().digits, "0-:00 AM");
    assert_eq!(c.take_save(), None);
    keys(&mut c, &[Character('1'), Character('3'), Character('0')]);
    assert_eq!(c.view().digits, "01:30 AM");
    assert_eq!(c.view().field, Some(2));
    assert_eq!(c.take_save(), None);
    keys(&mut c, &[Select]);
    assert_eq!(c.take_save().unwrap().alarms[0].minute, 90);

    keys(
        &mut c,
        &[
            Select,
            Character('1'),
            Character('2'),
            Character('0'),
            Character('0'),
            RIGHT,
        ],
    );
    assert_eq!(c.view().digits, "12:00 PM");
    assert_eq!(c.take_save(), None);
    keys(&mut c, &[Select]);
    assert_eq!(c.take_save().unwrap().alarms[0].minute, 720);

    keys(
        &mut c,
        &[
            Select,
            Character('1'),
            Character('2'),
            Character('0'),
            Character('0'),
            LEFT,
            Select,
        ],
    );
    assert_eq!(c.take_save().unwrap().alarms[0].minute, 0);
}

#[test]
fn twelve_hour_touch_edit_wraps_within_period_and_keeps_timer_durations() {
    let mut c = Clock::default();
    c.set_format(mintley_api::native::clock::TimeFormat { twelve_hour: true });
    c.state.alarms[0].minute = 0;
    keys(&mut c, &[RIGHT, Select, LEFT]);
    assert_eq!(c.view().digits, "11:00 AM");
    keys(&mut c, &[RIGHT, Select, RIGHT, Select, RIGHT]);
    assert_eq!(c.view().digits, "12:01 PM");
    assert_eq!(c.view().field, Some(2));
    assert_eq!(c.view().controls, ["AM", "Save & turn on", "PM"]);
    assert_eq!(c.take_save(), None);
    keys(&mut c, &[LEFT, Select]);
    assert_eq!(c.take_save().unwrap().alarms[0].minute, 1);
    let mut timer = ten_seconds();
    timer.set_format(mintley_api::native::clock::TimeFormat { twelve_hour: true });
    assert_eq!(timer.view().digits, "00:00:10");
}
