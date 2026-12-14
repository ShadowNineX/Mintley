use super::*;

const DAY: u64 = 1_797_120_000_000;

fn tick(app: &App, elapsed_ms: u64) {
    let utc = DAY + elapsed_ms;
    app.tick(
        utc,
        Duration::from_millis(elapsed_ms),
        DeviceStatus::at(utc, 0, None, false),
    );
}

#[test]
fn registry_and_timing_host_share_the_clock() {
    let host = App::default();
    let mut registry = host.clone();
    host.set_format(TimeFormat { twelve_hour: true });
    tick(&host, 0);

    assert_eq!(registry.id(), AppId::Clock);
    assert!(registry.navigation_uses_steps());
    assert!(matches!(registry.view("Home"), BuiltinView::Clock(view) if view.digits == "12:00 AM"));
    assert!(registry.gesture(Gesture::Hold(Zone::Left)).is_none());
    assert!(matches!(
        registry.input(Input::Move(1)),
        BuiltinAction::Changed
    ));
    assert!(matches!(
        registry.gesture(Gesture::Hold(Zone::Left)),
        Some(BuiltinAction::Changed)
    ));
    assert!(host.take_save().is_some());
    assert!(host.take_save().is_none());

    assert!(matches!(
        registry.input(Input::Select),
        BuiltinAction::Changed
    ));
    assert!(host.editing_alarm());
    assert!(registry.gesture(Gesture::Hold(Zone::Left)).is_none());
    assert!(matches!(registry.back(), BuiltinAction::Changed));
    assert!(!host.editing_alarm());
    assert!(matches!(registry.back(), BuiltinAction::Close));
}

#[test]
fn only_a_shown_alert_accepts_snooze_or_dismiss() {
    let host = App::default();
    let mut registry = host.clone();
    tick(&host, 0);
    for input in [
        Input::Move(1),
        Input::Move(1),
        Input::Select,
        Input::Move(-1),
        Input::Move(-1),
        Input::Select,
    ] {
        assert!(matches!(registry.input(input), BuiltinAction::Changed));
    }
    tick(&host, 10_000);

    assert!(host.alert());
    assert!(!host.alert_shown());
    assert!(!host.answer_alert(Input::Touch(Zone::Left)));
    assert!(matches!(host.take_alert_view(), Some(view) if view.alert));
    assert!(host.alert_shown());
    assert!(host.take_alert_view().is_none());
    assert!(!host.answer_alert(Input::Move(1)));
    assert!(host.answer_alert(Input::Touch(Zone::Left)));
    assert_eq!(host.deadline(), Some(DAY + 310_000));

    tick(&host, 310_000);
    assert!(host.alert());
    assert!(host.take_alert_view().is_some());
    assert!(host.answer_alert(Input::Touch(Zone::Right)));
    assert!(!host.alert());
    assert_eq!(host.deadline(), None);
}
