use super::*;
use crate::apps::trmnl::wire::{self, AccountStatus, Source};
use crate::os::{
    apps::{AppId, Failure, Report},
    navigation::NavigationInput as Input,
    runtime::Event,
    touch::{Chord, ChordGesture, Gesture, Zone},
};
use crate::ui::Screen;

const NOW: Duration = Duration::ZERO;

fn id(name: &str) -> UserAppId {
    UserAppId::parse(name).unwrap()
}

fn catalog(session: &mut Session, ids: &[&str]) {
    session.app(Report::CatalogStart(ids.len()));
    for name in ids {
        session.app(Report::CatalogEntry(id(name)));
    }
    session.app(Report::CatalogEnd);
}

fn apps(ids: &[&str]) -> Session {
    let mut session = Session::default();
    catalog(&mut session, ids);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    session
}

fn clock_card() -> Session {
    let mut session = apps(&["clock"]);
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    assert_eq!(session.launcher.focused_app(), AppId::User(id("clock")));
    session
}

#[test]
fn grid_navigation_works_with_keys_and_the_touchbar_on_a_partial_last_page() {
    let mut session = apps(&["alpha", "beta", "clock", "notes", "weather"]);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(
        session.gesture(Gesture::Chord(Chord::CenterRight, ChordGesture::Tap)),
        Effect::None
    );
    assert_eq!(session.launcher.focused_app(), AppId::User(id("beta")));
    assert_eq!(session.gesture(Gesture::SwipeRightThreeZones), Effect::None);
    assert_eq!(session.launcher.page(), (1, 2));
    assert_eq!(session.launcher.focused_app(), AppId::User(id("weather")));
    assert_eq!(session.input(Input::Page(-1)), Effect::None);
    assert_eq!(session.launcher.focused_app(), AppId::Settings);
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    assert_eq!(session.launcher.focused_app(), AppId::User(id("beta")));
}

#[test]
fn protected_apps_cannot_be_removed_and_holding_center_never_exits_home() {
    let mut session = apps(&[]);
    for app in AppId::SYSTEM {
        assert_eq!(session.launcher.focused_app(), app);
        assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
        assert_eq!(session.scene, Scene::Apps);
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.scene, Scene::Home);
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::Exit);
}

#[test]
fn removal_is_explicit_cancelable_and_bound_to_the_selected_id() {
    let mut session = clock_card();
    assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
    let Screen::App(prompt) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(prompt.title, "Remove Clock?");
    assert_eq!(prompt.controls, ["Cancel", "Remove", ""]);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
    catalog(&mut session, &["alpha", "clock"]);
    assert_eq!(session.input(Input::Select), Effect::Remove(id("clock")));
    assert_eq!(session.input(Input::Select), Effect::None);
}

#[test]
fn only_a_complete_catalog_can_cancel_a_stale_prompt_or_close_a_removed_guest() {
    let mut session = clock_card();
    assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
    session.app(Report::CatalogStart(2));
    session.app(Report::CatalogEntry(id("other")));
    session.app(Report::CatalogEnd);
    assert_eq!(session.scene, Scene::Remove(id("clock")));
    catalog(&mut session, &["other"]);
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.input(Input::Select), Effect::Run(id("other")));
    session.page(Box::new(Page::new("Other", "Example").unwrap()));
    session.app(Report::Result(0));
    catalog(&mut session, &[]);
    assert_eq!(session.scene, Scene::Apps);
    assert!(session.guest.is_none());
}

#[test]
fn clock_survives_settings_and_returns_to_the_same_card() {
    let mut session = clock_card();
    assert_eq!(session.input(Input::Select), Effect::Run(id("clock")));
    session.page(Box::new(Page::new("09:00", "Local time").unwrap()));
    session.app(Report::Result(0));
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    session.page(Box::new(Page::new("09:01", "Local time").unwrap()));
    session.app(Report::Result(0));
    assert!(session.next_frame(NOW).is_none());
    assert_eq!(session.input(Input::Back), Effect::None);
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.title, "09:01");
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::Close);
    assert_eq!(session.launcher.focused_app(), AppId::User(id("clock")));
    assert_eq!(session.scene, Scene::Apps);
}

#[test]
fn failures_and_no_page_results_return_to_apps_with_a_reason() {
    let mut session = clock_card();
    for report in [
        Report::Fault(Failure::Trap),
        Report::Rejected(Failure::Memory),
        Report::Result(42),
    ] {
        assert_eq!(session.input(Input::Select), Effect::Run(id("clock")));
        session.app(report);
        let Screen::Apps(view) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert!(!view.status.is_empty());
        assert!(view.can_open);
    }
}

#[test]
fn settings_and_player_return_to_their_actual_parent() {
    let mut session = apps(&[]);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    for _ in 0..2 {
        assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    }
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::READ_SETTINGS.into())
    );
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.layer, Layer::Settings);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::OPEN.into())
    );
    let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(player.controls[0], "Apps");
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Right)),
        Effect::Trmnl(format!("{}{}", wire::CLOSE, wire::READ_SETTINGS))
    );
    assert_eq!(session.input(Input::Back), Effect::Trmnl(wire::OPEN.into()));
    assert_eq!(session.scene, Scene::Player(Origin::Apps));
    assert_eq!(
        session.input(Input::Back),
        Effect::Trmnl(wire::CLOSE.into())
    );
    assert_eq!(session.scene, Scene::Apps);
}

#[test]
fn hidden_background_changes_idle_ticks_and_sleep_do_not_redraw() {
    let mut session = apps(&[]);
    assert!(session.next_frame(NOW).is_some());
    session.timer(View::Running(24));
    session.trmnl(wire::Report::Account(AccountStatus::Ready));
    assert!(session.next_frame(NOW).is_none());
    session.set_asleep(true);
    session.status(DeviceStatus::at(60_000, 0, Some(99), true));
    assert!(session.next_frame(NOW).is_none());
    let wake = Gesture::Tap(Zone::Center);
    assert_eq!(session.gesture(wake), Effect::Device(Event::Touch(wake)));
    session.set_asleep(false);
    let frame = session.next_frame(NOW).unwrap();
    assert!(!frame.scene_changed);
    assert!(matches!(frame.screen, Screen::Apps(_)));
    assert!(session.next_frame(NOW).is_none());
}

#[test]
fn fullscreen_ignores_hidden_status_and_shows_toasts_only_until_expiry() {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::OPEN.into())
    );
    session.trmnl(wire::Report::Preferences {
        source: Source::Local,
        seconds: 900,
        fullscreen: true,
    });
    assert!(session.next_frame(NOW).is_some());
    session.status(DeviceStatus::at(60_000, 0, Some(99), true));
    assert!(session.next_frame(NOW).is_none());
    session.toast(Box::new(Toast::new("Saved").unwrap()), NOW);
    assert_eq!(session.next_frame(NOW).unwrap().toast, "Saved");
    assert!(session.next_frame(Duration::from_secs(3)).is_none());
    assert_eq!(
        session.next_frame(Duration::from_secs(4)).unwrap().toast,
        ""
    );
    assert!(session.next_frame(Duration::from_secs(5)).is_none());
}

#[test]
fn keyboard_delete_requests_confirmation_and_escape_cancels() {
    let mut session = clock_card();
    assert_eq!(session.input(Input::Delete), Effect::None);
    assert_eq!(session.scene, Scene::Remove(id("clock")));
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert!(session.launcher.contains(id("clock")));
}

#[test]
fn starting_firmware_cannot_lose_a_player_open_command() {
    let mut session = Session::default();
    session.set_available(false);
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Home(home) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(!home.can_open);
    session.set_available(true);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::OPEN.into())
    );
}

#[test]
fn timer_gestures_keep_their_meaning_when_opened_from_apps() {
    let mut session = apps(&[]);
    assert_eq!(session.input(Input::Select), Effect::None);
    let pause = Gesture::SwipeLeftThreeZones;
    assert_eq!(session.gesture(pause), Effect::Device(Event::Touch(pause)));
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Timer(Origin::Apps));
    assert_eq!(
        session.gesture(Gesture::DoubleTap(Zone::Right)),
        Effect::None
    );
    assert_eq!(session.scene, Scene::Apps);
}

#[test]
fn trmnl_preferences_keep_the_menu_selection_and_skip_read_only_rows() {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::OPEN.into())
    );
    let _ = session.input(Input::Connectivity);
    session.trmnl(wire::Report::Preferences {
        source: Source::Local,
        seconds: 900,
        fullscreen: false,
    });
    session.trmnl(wire::Report::Account(AccountStatus::Ready));
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(rate) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(rate.focus, 2);
    assert_eq!(rate.entries[1].detail, "Current");
    assert_eq!(session.input(Input::Back), Effect::None);
    let Screen::Settings(menu) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(menu.focus, 2);
    for _ in 0..4 {
        assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    let Screen::Settings(info) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(info.title, "Device information");
    assert_eq!(info.focus, 0);
}
