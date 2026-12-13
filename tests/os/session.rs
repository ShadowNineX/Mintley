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

#[test]
fn three_rapid_releases_advance_three_cards_and_settle_once() {
    use crate::drivers::iqs323::TouchStream;
    use crate::os::navigation::{NavigationBurst, Response};
    let mut session = Session::default();
    session.next_frame(NOW).unwrap();
    let mut input = TouchStream::default();
    let mut burst = NavigationBurst::default();
    let mut queued = Vec::new();
    // Capture while the previous panel update blocks the UI.
    for ms in [0, 90, 180] {
        assert_eq!(input.sample(ms, Some([0, 32, 0, 0, 0, 7])), [None; 2]);
        assert_eq!(input.sample(ms + 40, Some([0; 6])), [None; 2]);
        let step = input.take_step(false).unwrap();
        assert_eq!(step, Gesture::Tap(Zone::Right));
        queued.push((ms + 40, step));
    }
    for (ms, step) in queued {
        assert_eq!(session.gesture(step), Effect::None);
        burst.record(ms, session.navigating());
    }
    assert_eq!(session.launcher.home_focus(), 3);
    assert_eq!(burst.response(239, false, false), Response::Wait);
    assert_eq!(burst.response(240, false, false), Response::Preview);
    assert_eq!(burst.response(290, true, false), Response::Wait);
    assert_eq!(burst.response(310, false, false), Response::Preview);
    assert!(
        !session
            .next_frame(Duration::from_millis(310))
            .unwrap()
            .scene_changed
    );
    assert_eq!(input.sample(530, None), [None; 2]);
    assert_eq!(burst.response(2789, false, false), Response::Preview);
    assert_eq!(burst.response(2790, false, false), Response::Settle);
    assert_eq!(burst.response(2791, false, false), Response::Normal);
}

#[test]
fn keyboard_waits_for_quiet_even_while_a_center_tap_is_pending() {
    use crate::os::navigation::{NavigationBurst, Response};
    let mut burst = NavigationBurst::default();
    burst.record(0, true);
    assert_eq!(burst.response(70, false, true), Response::Preview);
    assert_eq!(burst.response(2500, false, true), Response::Preview);
    assert_eq!(burst.response(4999, true, true), Response::Preview);
    assert_eq!(burst.response(5100, false, true), Response::Preview);
    burst.record(5400, true);
    assert_eq!(burst.response(10399, false, true), Response::Preview);
    assert_eq!(burst.response(10400, false, true), Response::Settle);
    assert_eq!(burst.response(10401, false, true), Response::Normal);
    burst.record(11000, true);
    burst.record(11200, false);
    assert_eq!(burst.response(11200, false, false), Response::Normal);
}

#[test]
fn only_keyboard_swipes_and_flicks_send_row_commands_on_the_strip() {
    use crate::apps::settings::{Command, Report as RadioReport};
    use Gesture::*;
    let mut session = Session::default();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(matches!(
        session.input(Input::Select),
        Effect::Radio(Command::Scan(_))
    ));
    for line in [
        "MINTLEY RADIO WIFI RESET",
        "MINTLEY RADIO WIFI ITEM 4d696e746c65792d53696d -30 1",
        "MINTLEY RADIO WIFI STATE ready",
    ] {
        session.radio(RadioReport::from_line(line).unwrap());
    }
    assert!(matches!(
        session.input(Input::Select),
        Effect::Radio(Command::OpenKeyboard(_))
    ));
    assert!(session.typing());
    for (left, right) in [
        (FlickLeft, FlickRight),
        (SwipeLeft, SwipeRight),
        (SwipeLeftTwoZones, SwipeRightTwoZones),
        (SwipeLeftThreeZones, SwipeRightThreeZones),
    ] {
        assert_eq!(session.gesture(left), Effect::Radio(Command::MoveRow(-1)));
        assert_eq!(session.gesture(right), Effect::Radio(Command::MoveRow(1)));
    }
    for (zone, delta) in [(Zone::Left, -1), (Zone::Right, 1)] {
        for action in [Tap(zone), DoubleTap(zone)] {
            assert_eq!(
                session.gesture(action),
                Effect::Radio(Command::MoveKey(delta))
            );
        }
    }
    for action in [
        Tap(Zone::Center),
        DoubleTap(Zone::Center),
        Hold(Zone::Right),
    ] {
        assert_eq!(session.gesture(action), Effect::None);
    }
    assert_eq!(session.input(Input::Touch(Zone::Center)), Effect::None);
    assert_eq!(
        session.gesture(Hold(Zone::Center)),
        Effect::Radio(Command::SelectKey)
    );
    assert_eq!(
        session.gesture(Hold(Zone::Left)),
        Effect::Radio(Command::DeleteKey)
    );
    assert!(session.typing());
    for combo in crate::os::touch::Chord::ALL {
        assert_eq!(
            session.gesture(Chord(combo, ChordGesture::Tap)),
            Effect::None
        );
    }
}

#[test]
fn flash_mode_needs_board_support_and_a_visible_confirmation() {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert!(
        !session
            .settings
            .view()
            .controls
            .iter()
            .any(|c| c.label == "System")
    );
    session.enable_flash_mode();
    for _ in 0..5 {
        assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    }
    assert_eq!(session.gesture(Gesture::Tap(Zone::Center)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(matches!(session.next_frame(NOW).unwrap().screen,
        Screen::App(view) if view.title == "Enter flash mode?"));
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    assert_eq!(session.input(Input::Select), Effect::None);
    session.next_frame(NOW).unwrap();
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Center)),
        Effect::EnterFlashMode
    );
    session.flash_mode_feedback(true);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Flash
    ));
}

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
    assert_eq!(session.input(Input::Select), Effect::None);
    session.next_frame(NOW).unwrap();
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
    assert_eq!(
        session.input(Input::Back),
        Effect::Trmnl(wire::RESUME.into())
    );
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

#[test]
fn trmnl_pairing_shows_the_device_address_failure_and_saved_id() {
    let mut session = Session::default();
    session.status(DeviceStatus::at(0, 0, None, true));
    let _ = session.input(Input::Move(2));
    let _ = session.input(Input::Select);
    let _ = session.input(Input::Connectivity);
    session.trmnl(wire::Report::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    for _ in 0..5 {
        let _ = session.input(Input::Vertical(1));
    }
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl("^identity\n".into())
    );
    for (state, id, label) in [
        ("ready", "-", "Not paired"),
        ("unregistered", "-", "Not recognized"),
        ("linked", "ABC123", "ABC123"),
    ] {
        let line = format!("MINTLEY TRMNL PAIRING {state} 34:00:00:00:00:01 {id}");
        session.trmnl(wire::Report::decode(&line).unwrap());
        let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(page.entries[1].label, "Device MAC address");
        assert_eq!(page.entries[1].detail, "34:00:00:00:00:01");
        assert_eq!(page.entries[2].detail, label);
        if state == "linked" {
            assert_eq!(page.entries[0].detail, "Paired");
            assert!(page.entries.iter().all(|row| !row.enabled));
            assert_eq!(page.focus, 0);
            assert_eq!(session.input(Input::Select), Effect::None);
            let Screen::Settings(menu) = session.next_frame(NOW).unwrap().screen else {
                panic!()
            };
            assert_eq!(menu.entries[5].label, "Device pairing");
            assert_eq!(menu.entries[5].detail, "Paired");
        }
        if state == "ready" {
            assert_eq!(page.focus, 1);
            assert_eq!(
                session.input(Input::Select),
                Effect::Trmnl("^pair\n".into())
            );
        }
    }
}

#[test]
fn navigation_visibility_is_global_and_never_disables_touch() {
    let mut session = Session::default();
    session.enable_flash_mode();
    let _ = session.input(Input::Connectivity);
    let _ = session.input(Input::Move(4));
    assert_eq!(session.input(Input::Select), Effect::HideNavigation(true));
    session.set_navigation_hidden(true);
    let frame = session.next_frame(NOW).unwrap();
    assert!(frame.navigation_hidden);
    let Screen::Settings(page) = frame.screen else {
        panic!()
    };
    let row = page
        .controls
        .iter()
        .find(|row| row.action == page.focus)
        .unwrap();
    assert_eq!(row.label, "Hide navigation bar");
    assert!(row.checked && row.toggle);
    let _ = session.input(Input::Back);
    assert!(session.next_frame(NOW).unwrap().navigation_hidden);
    let _ = session.gesture(Gesture::Tap(Zone::Right));
    let _ = session.gesture(Gesture::Tap(Zone::Center));
    let _ = session.input(Input::Move(4));
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Center)),
        Effect::HideNavigation(false)
    );
    session.set_navigation_hidden(false);
    assert!(!session.next_frame(NOW).unwrap().navigation_hidden);
}

#[test]
fn clock_wakes_retain_the_player_and_real_link_changes_redraw_it() {
    let mut session = paired_player(true);
    let _ = session.input(Input::Back);
    assert!(!session.next_frame(NOW).unwrap().status_only);
    assert!(session.clock_visible());
    session.timer_status(DeviceStatus::at(60_000, 0, Some(99), false));
    let frame = session.next_frame(NOW).unwrap();
    assert!(frame.status_only && frame.status.wifi_online());
    assert!(session.next_frame(NOW).is_none());
    session.status(DeviceStatus::at(60_000, 0, Some(99), false));
    let frame = session.next_frame(NOW).unwrap();
    assert!(!frame.status_only && !frame.status.wifi_online());
    session.status(DeviceStatus::at(60_000, 0, Some(99), true));
    session.trmnl(wire::Report::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: true,
    });
    session.next_frame(NOW).unwrap();
    assert!(!session.clock_visible());
    session.timer_status(DeviceStatus::at(120_000, 0, Some(98), false));
    assert!(session.next_frame(NOW).is_none());
}

#[test]
fn settings_samples_capacity_on_entry_and_explicit_refresh_only() {
    let mut session = Session::default();
    assert!(!session.take_resource_request());
    let _ = session.input(Input::Connectivity);
    assert!(session.take_resource_request());
    assert!(!session.take_resource_request());
    let crate::os::wire::Report::Resources(snapshot) = crate::os::wire::decode_report(
        "MINTLEY RESOURCES 131072 262144 5242880 8388608 6291456 9437184",
    )
    .unwrap() else {
        panic!()
    };
    session.resources(snapshot);
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    let storage = &page.controls[3];
    assert_eq!(storage.label, "Storage & memory");
    assert_eq!(storage.detail, "33% used, 6.0 MiB available");
    session.resources(snapshot);
    assert!(session.next_frame(NOW).is_none());
    let _ = session.input(Input::Move(3));
    let _ = session.input(Input::Select);
    assert!(session.take_resource_request());
    assert!(!session.take_resource_request());
    let Screen::Settings(detail) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(detail.usage[0].amount, "3.0 MiB used of 9.0 MiB");
    assert_eq!(detail.usage[1].amount, "128 KiB used of 256 KiB");
    assert_eq!(detail.usage[2].amount, "3.0 MiB used of 8.0 MiB");
    let _ = session.input(Input::Touch(Zone::Center));
    assert!(session.take_resource_request());
    assert!(!session.take_resource_request());
    let _ = session.input(Input::Touch(Zone::Left));
    let Screen::Settings(menu) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(menu.focus, storage.action);
    let _ = session.input(Input::Move(-3));
    let _ = session.input(Input::Select);
    assert!(!session.take_resource_request());
    let _ = session.input(Input::Back);
    assert!(session.take_resource_request());
}

#[test]
fn only_network_sources_offer_wifi_and_resume_the_player_after_settings() {
    for source in Source::ALL {
        let mut session = Session::default();
        let _ = session.input(Input::Move(2));
        let _ = session.input(Input::Select);
        session.trmnl(wire::Report::Preferences {
            source,
            seconds: 900,
            fullscreen: true,
        });
        let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        if source == Source::Local {
            assert!(player.fullscreen);
            assert_eq!(
                session.input(Input::Select),
                Effect::Trmnl(wire::NEXT.into())
            );
            continue;
        }
        assert!(!player.fullscreen);
        assert!(player.message.contains("Connect to Wi-Fi"));
        assert_eq!(player.controls[1], "Connect to Wi-Fi");
        session.radio(crate::apps::settings::Report::Power(
            crate::os::wire::Radio::Wifi,
            false,
            String::new(),
        ));
        assert_eq!(session.gesture(Gesture::Tap(Zone::Center)), Effect::None);
        let Screen::Settings(wifi) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(wifi.title, "Wi-Fi");
        assert_eq!(wifi.controls[0].label, "Back to app");
        assert!(!wifi.controls[1].checked);
        assert_eq!(session.input(Input::Back), Effect::None);
        assert_eq!(session.layer, Layer::Foreground);
        assert_eq!(session.input(Input::Select), Effect::None);
        session.radio(crate::apps::settings::Report::Power(
            crate::os::wire::Radio::Wifi,
            true,
            String::new(),
        ));
        session.status(DeviceStatus::at(0, 0, None, true));
        assert_eq!(session.input(Input::Back), Effect::None);
        let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert!(player.fullscreen);
        assert_eq!(
            session.input(Input::Select),
            Effect::Trmnl(wire::NEXT.into())
        );
        session.status(DeviceStatus::at(0, 0, None, false));
        let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(player.controls[1], "Connect to Wi-Fi");
    }
}

#[test]
fn offline_pairing_returns_to_the_same_action_without_auto_pairing() {
    let mut session = Session::default();
    let _ = session.input(Input::Connectivity);
    let _ = session.input(Input::Move(2));
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::READ_SETTINGS.into())
    );
    session.trmnl(wire::Report::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    for _ in 0..5 {
        let _ = session.input(Input::Move(1));
    }
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl("^identity\n".into())
    );
    session.trmnl(wire::Report::decode("MINTLEY TRMNL PAIRING ready 34:00:00:00:00:01 -").unwrap());
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.entries[0].label, "Connect to Wi-Fi");
    assert_eq!(session.input(Input::Select), Effect::None);
    session.status(DeviceStatus::at(0, 0, None, true));
    assert_eq!(
        session.input(Input::Back),
        Effect::Trmnl(wire::READ_SETTINGS.into())
    );
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.title, "Pair with TRMNL");
    assert_eq!(page.entries[0].label, "Pair with website");
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl("^pair\n".into())
    );
}

fn paired_player(online: bool) -> Session {
    let mut session = Session::default();
    session.status(DeviceStatus::at(0, 0, None, online));
    let _ = session.input(Input::Move(2));
    let _ = session.input(Input::Select);
    let _ = session.input(Input::Connectivity);
    session.trmnl(
        wire::Report::decode("MINTLEY TRMNL PAIRING linked 34:00:00:00:00:01 ABC123").unwrap(),
    );
    session.trmnl(wire::Report::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    session.trmnl(wire::Report::Account(AccountStatus::Setup));
    session
}

#[test]
fn restored_link_is_read_only_without_wifi_or_an_account_key() {
    for online in [false, true] {
        let mut session = paired_player(online);
        let Screen::Settings(menu) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(menu.entries[5].detail, "Paired");
        assert!(!menu.status.contains("key"));
        for _ in 0..5 {
            let _ = session.input(Input::Move(1));
        }
        assert_eq!(
            session.input(Input::Select),
            Effect::Trmnl("^identity\n".into())
        );
        let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(page.title, "Device pairing");
        assert_eq!(page.entries[2].detail, "ABC123");
        assert!(page.entries.iter().all(|row| !row.enabled));
        assert_eq!(session.input(Input::Select), Effect::None);
    }
}

fn open_special(session: &mut Session) {
    for _ in 0..6 {
        let _ = session.gesture(Gesture::Tap(Zone::Right));
    }
    assert_eq!(session.gesture(Gesture::Tap(Zone::Center)), Effect::None);
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.title, "Special functions");
}

#[test]
fn a_website_identification_can_interrupt_and_resume_the_playlist() {
    let mut session = paired_player(true);
    let _ = session.input(Input::Back);
    session.trmnl(wire::Report::decode("MINTLEY TRMNL STATE current").unwrap());
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(_)
    ));

    // The ordinary display check-in can return Identify without a local request.
    session.trmnl(wire::Report::decode("MINTLEY TRMNL STATE identified").unwrap());
    let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(player.title, "ABC123");
    assert_eq!(player.message, "TRMNL Friendly ID");
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Center)),
        Effect::Trmnl(wire::NEXT.into())
    );
    session.trmnl(wire::Report::decode("MINTLEY TRMNL STATE current").unwrap());
    let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(player.title, "TRMNL");
}

#[test]
fn identify_runs_once_and_can_show_the_id_without_a_download() {
    let mut session = paired_player(true);
    open_special(&mut session);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl("^special identify\n".into())
    );
    session.trmnl(wire::Report::decode("MINTLEY TRMNL STATE identified").unwrap());
    let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(player.title, "ABC123");
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::NEXT.into())
    );
}

#[test]
fn cloud_email_requires_explicit_confirmation_and_offline_actions_route_to_wifi() {
    let mut session = paired_player(false);
    open_special(&mut session);
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.title, "Wi-Fi");
    let mut session = paired_player(true);
    open_special(&mut session);
    for _ in 0..3 {
        let _ = session.input(Input::Move(1));
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.focus, 0);
    assert_eq!(page.controls[0].label, "Cancel");
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    let _ = session.input(Input::Move(1));
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl("^special send_to_me\n".into())
    );
    session.trmnl(wire::Report::decode("MINTLEY TRMNL STATE action-failed").unwrap());
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(wire::NEXT.into())
    );
}
