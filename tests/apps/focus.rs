use super::*;

#[test]
fn start_pause_resume_and_reset() {
    let mut timer = Timer::default();
    assert_eq!(timer.view(0), View::Ready);
    assert!(!timer.update(0, Some(Command::Pause)));
    assert!(timer.update(1_000, Some(Command::Start)));
    assert!(!timer.update(5_000, Some(Command::Start)));
    assert_eq!(timer.view(61_000), View::Running(24));
    assert!(timer.update(62_234, Some(Command::Pause)));
    assert_eq!(timer.view(SESSION_MS * 10), View::Paused(24));
    assert!(!timer.update(SESSION_MS * 10, Some(Command::Pause)));
    assert!(timer.update(100_000, Some(Command::Start)));
    assert_eq!(timer.next_refresh_at_ms(100_000), Some(158_766));
    assert!(timer.update(200_000, Some(Command::Reset)));
    assert_eq!(timer.view(200_000), View::Ready);
    assert!(!timer.update(200_000, Some(Command::Reset)));
}

#[test]
fn refresh_changes_on_minute_boundaries_and_completion() {
    let mut timer = Timer::default();
    timer.update(10, Some(Command::Start));
    assert_eq!(timer.view(1_010), timer.view(10));
    assert_eq!(timer.next_refresh_at_ms(1_010), Some(60_010));
    assert_eq!(timer.view(60_009), View::Running(25));
    assert_eq!(timer.view(60_010), View::Running(24));
    assert_eq!(timer.view(SESSION_MS + 9), View::Running(1));
    assert_eq!(
        timer.next_refresh_at_ms(SESSION_MS + 9),
        Some(SESSION_MS + 10)
    );
    assert!(timer.update(SESSION_MS + 10, Some(Command::Pause)));
    assert_eq!(timer.view(SESSION_MS + 10), View::Finished);
    assert_eq!(timer.next_refresh_at_ms(SESSION_MS + 10), None);
    assert!(timer.update(SESSION_MS + 10, Some(Command::Start)));
    assert_eq!(timer.view(SESSION_MS + 10), View::Running(25));
}

#[test]
fn snapshots_round_trip_every_state() {
    let mut timer = Timer::default();
    for (now, command) in [
        (0, None),
        (0, Some(Command::Start)),
        (12_345, Some(Command::Pause)),
        (100_000, Some(Command::Start)),
        (SESSION_MS * 2, None),
    ] {
        timer.update(now, command);
        assert_eq!(Timer::from_snapshot(&timer.snapshot()), Some(timer));
    }
}

#[test]
fn malformed_snapshots_are_rejected() {
    let ready = Timer::default().snapshot();
    assert_eq!(Timer::from_snapshot(&ready[..9]), None);
    for (index, bad_byte) in [(0, 2), (1, 1), (1, 2), (1, 9), (2, 1)] {
        let mut corrupted = ready;
        corrupted[index] = bad_byte;
        assert_eq!(Timer::from_snapshot(&corrupted), None);
    }
}

#[cfg(feature = "ui")]
#[test]
fn presenter_updates_its_view_and_forwards_timer_gestures() {
    let mut app = App::default();
    assert_eq!(app.id(), AppId::FocusTimer);
    assert!(matches!(app.view("Back"), BuiltinView::Focus(View::Ready)));
    assert!(app.report(BuiltinReport::Focus(View::Running(24))));
    assert!(!app.report(BuiltinReport::Focus(View::Running(24))));
    assert!(!app.report(BuiltinReport::Text("unrelated")));
    assert!(matches!(
        app.view("Back"),
        BuiltinView::Focus(View::Running(24))
    ));
    assert!(matches!(
        app.input(NavigationInput::Touch(Zone::Left)),
        BuiltinAction::DeviceTouch(Gesture::Tap(Zone::Left))
    ));
    assert!(matches!(
        app.gesture(Gesture::SwipeLeft),
        Some(BuiltinAction::DeviceTouch(Gesture::SwipeLeft))
    ));
    assert!(matches!(
        app.gesture(Gesture::DoubleTap(Zone::Right)),
        Some(BuiltinAction::Close)
    ));
}
