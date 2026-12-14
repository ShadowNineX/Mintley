use super::*;
use crate::apps::trmnl::{
    PlayerCommand, PlayerUpdate,
    special::Special,
    wire::{AccountStatus, Pairing, Source, Status},
};
use crate::drivers::display::FrameUpdate;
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
    use crate::os::navigation::{NavigationBurst, Response};
    use mintley_services::iqs323::TouchStream;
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
    assert_eq!(session.home_focus, 3);
    assert_eq!(burst.response(239, false, false), Response::Wait);
    assert_eq!(burst.response(240, false, false), Response::Preview);
    assert_eq!(burst.response(290, true, false), Response::Wait);
    assert_eq!(burst.response(310, false, false), Response::Preview);
    assert_eq!(
        session
            .next_frame(Duration::from_millis(310))
            .unwrap()
            .update,
        FrameUpdate::Content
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
            .settings()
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

fn run_guest(effect: Effect, app: &str) -> GuestLaunch {
    let Effect::Run(launch) = effect else {
        panic!("expected a guest launch, got {effect:?}");
    };
    assert_eq!(launch.id, id(app));
    launch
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
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    session
}

fn notes_card() -> Session {
    let mut session = apps(&["notes"]);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    assert_eq!(session.launcher.focused_app(), AppId::User(id("notes")));
    session
}

#[test]
fn native_clock_opens_without_guests_and_returns_to_its_origin() {
    let mut session = Session::default();
    assert_eq!(UserAppId::parse("clock"), None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Clock(_)
    ));
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Home(_)
    ));

    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    assert_eq!(session.launcher.focused_app(), AppId::Clock);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Clock(_)
    ));
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.input(Input::Delete), Effect::None);
    let Screen::Apps(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(!view.can_remove);
    assert_eq!(session.launcher.focused_app(), AppId::Clock);
}

#[test]
fn grid_navigation_works_with_keys_and_the_touchbar_on_a_partial_last_page() {
    let mut session = apps(&["beta", "demo", "notes", "weather"]);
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
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::Exit);
}

#[test]
fn removal_is_explicit_cancelable_and_bound_to_the_selected_id() {
    let mut session = notes_card();
    assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
    let Screen::App(prompt) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(prompt.title, "Remove Notes?");
    assert_eq!(prompt.controls, ["Cancel", "Remove", ""]);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
    catalog(&mut session, &["alpha", "notes"]);
    assert_eq!(session.input(Input::Select), Effect::None);
    session.next_frame(NOW).unwrap();
    assert_eq!(session.input(Input::Select), Effect::Remove(id("notes")));
    assert_eq!(session.input(Input::Select), Effect::None);
}

#[test]
fn only_a_complete_catalog_can_cancel_a_stale_prompt_or_close_a_removed_guest() {
    let mut session = notes_card();
    assert_eq!(session.gesture(Gesture::Hold(Zone::Right)), Effect::None);
    session.app(Report::CatalogStart(2));
    session.app(Report::CatalogEntry(id("other")));
    session.app(Report::CatalogEnd);
    assert_eq!(session.scene, Scene::Remove(id("notes")));
    catalog(&mut session, &["other"]);
    assert_eq!(session.scene, Scene::Apps);
    let launch = run_guest(session.input(Input::Select), "other");
    session.guest_page(launch, Box::new(Page::new("Other", "Example").unwrap()));
    session.guest_report(launch, GuestReport::Result(0));
    catalog(&mut session, &[]);
    assert_eq!(session.scene, Scene::Apps);
    assert!(session.guest.is_none());
    assert!(session.guest_launch().is_none());
}

#[test]
fn guest_survives_settings_and_returns_to_the_same_card() {
    let mut session = notes_card();
    let launch = run_guest(session.input(Input::Select), "notes");
    session.guest_page(launch, Box::new(Page::new("Draft", "Notes").unwrap()));
    session.guest_report(launch, GuestReport::Result(0));
    assert_eq!(session.guest_foreground(), Some(id("notes")));
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert_eq!(session.guest_foreground(), None);
    assert_eq!(session.guest_launch(), Some(launch));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    session.guest_page(launch, Box::new(Page::new("Edited", "Notes").unwrap()));
    session.guest_report(launch, GuestReport::Result(0));
    assert!(session.next_frame(NOW).is_none());
    assert_eq!(session.input(Input::Back), Effect::None);
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.title, "Edited");
    assert_eq!(session.guest_foreground(), Some(id("notes")));
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::Close);
    assert_eq!(session.guest_foreground(), None);
    assert_eq!(session.guest_launch(), None);
    assert_eq!(session.launcher.focused_app(), AppId::User(id("notes")));
    assert_eq!(session.scene, Scene::Apps);
}

#[test]
fn failures_and_no_page_results_return_to_apps_with_a_reason() {
    let mut session = notes_card();
    for report in [
        GuestReport::Fault(Failure::Trap),
        GuestReport::Rejected(Failure::Memory),
        GuestReport::Result(42),
    ] {
        let launch = run_guest(session.input(Input::Select), "notes");
        session.guest_report(launch, report);
        let Screen::Apps(view) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert!(!view.status.is_empty());
        assert!(view.can_open);
    }
}

#[test]
fn closing_before_a_result_allows_reopening_and_ignores_stale_guest_events() {
    let mut session = notes_card();
    let first = run_guest(session.input(Input::Select), "notes");
    assert_eq!(session.guest_launch(), Some(first));
    assert!(!session.launcher.can_open());
    assert_eq!(session.input(Input::Back), Effect::Close);
    assert_eq!(session.guest_launch(), None);
    assert!(session.launcher.can_open());

    session.guest_report(first, GuestReport::Running);
    assert!(session.launcher.can_open());
    let current = run_guest(session.input(Input::Select), "notes");
    assert_eq!(first, GuestLaunch::new(id("notes"), 1).unwrap());
    assert_eq!(current, GuestLaunch::new(id("notes"), 2).unwrap());
    let wrong_app = GuestLaunch::new(id("other"), 2).unwrap();
    for stale in [first, wrong_app] {
        session.guest_page(stale, Box::new(Page::new("Stale", "Notes").unwrap()));
        session.guest_report(stale, GuestReport::Fault(Failure::Trap));
        session.guest_report(stale, GuestReport::Closed);
    }
    assert_eq!(session.guest_launch(), Some(current));
    assert!(session.guest.is_none());
    assert!(!session.launcher.can_open());

    session.guest_page(current, Box::new(Page::new("Current", "Notes").unwrap()));
    session.guest_report(current, GuestReport::Result(0));
    assert!(session.launcher.can_open());
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!("expected the current guest page");
    };
    assert_eq!(view.title, "Current");
    use crate::os::permissions::{Permission, Prompt, Scope};
    assert!(session.permission(Prompt {
        token: 1,
        app: AppId::User(current.id),
        permission: Permission::Notifications,
        scope: Scope::App,
    }));
    session.guest_report(current, GuestReport::Closed);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Apps(_)
    ));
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
        Effect::Trmnl(PlayerCommand::ReadSettings)
    );
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.layer, Layer::SETTINGS);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Open)
    );
    let frame = session.next_frame(NOW).unwrap();
    assert_eq!(frame.update, FrameUpdate::Clean);
    let Screen::App(player) = frame.screen else {
        panic!()
    };
    assert_eq!(player.controls[0], "Apps");
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Right)),
        Effect::Trmnl(PlayerCommand::PauseForSettings)
    );
    // The Settings page must reach the panel before returning to the
    // player counts as a transition away from a different visible scene.
    let settings = session.next_frame(NOW).unwrap();
    assert!(matches!(settings.screen, Screen::Settings(_)));
    assert_eq!(settings.update, FrameUpdate::Scene);
    assert_eq!(
        session.input(Input::Back),
        Effect::Trmnl(PlayerCommand::Resume)
    );
    assert_eq!(session.scene, Scene::Builtin(AppId::Trmnl, Origin::Apps));
    assert_eq!(session.next_frame(NOW).unwrap().update, FrameUpdate::Clean);
    assert_eq!(
        session.gesture(Gesture::Hold(Zone::Center)),
        Effect::Trmnl(PlayerCommand::Close)
    );
    assert_eq!(session.scene, Scene::Apps);
    assert!(!session.trmnl_foreground());
}

#[test]
fn center_hold_leaves_startup_player_without_reopening_it_or_changing_startup() {
    let mut session = Session::on_device("TRMNL X");
    session.startup(Some(AppId::Trmnl));
    assert_eq!(session.boot(), Effect::Trmnl(PlayerCommand::Open));
    assert!(session.trmnl_foreground());
    assert_eq!(session.next_frame(NOW).unwrap().update, FrameUpdate::Clean);
    assert_eq!(
        session.gesture(Gesture::Hold(Zone::Center)),
        Effect::Trmnl(PlayerCommand::Close)
    );
    assert!(!session.trmnl_foreground());
    assert_eq!(session.scene, Scene::Home);
    assert_eq!(session.startup, Some(AppId::Trmnl));
    assert_eq!(session.boot(), Effect::None);
}

#[test]
fn hidden_background_changes_idle_ticks_and_sleep_do_not_redraw() {
    let mut session = apps(&[]);
    assert!(session.next_frame(NOW).is_some());
    session.timer(View::Running(24));
    session.trmnl(PlayerUpdate::Account(AccountStatus::Ready));
    assert!(session.next_frame(NOW).is_none());
    session.set_asleep(true);
    session.status(DeviceStatus::at(60_000, 0, Some(99), true));
    assert!(session.next_frame(NOW).is_none());
    let wake = Gesture::Tap(Zone::Center);
    assert_eq!(session.gesture(wake), Effect::Device(Event::Touch(wake)));
    session.set_asleep(false);
    let frame = session.next_frame(NOW).unwrap();
    assert_eq!(frame.update, FrameUpdate::Content);
    assert!(matches!(frame.screen, Screen::Apps(_)));
    assert!(session.next_frame(NOW).is_none());
}

#[test]
fn fullscreen_ignores_hidden_status_and_shows_toasts_only_until_expiry() {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Open)
    );
    session.trmnl(PlayerUpdate::Preferences {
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
    let mut session = notes_card();
    assert_eq!(session.input(Input::Delete), Effect::None);
    assert_eq!(session.scene, Scene::Remove(id("notes")));
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert!(session.launcher.contains(id("notes")));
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
        Effect::Trmnl(PlayerCommand::Open)
    );
}

#[test]
fn timer_gestures_keep_their_meaning_when_opened_from_apps() {
    let mut session = apps(&[]);
    assert_eq!(
        session.launcher.startup_apps().collect::<Vec<_>>(),
        AppId::SYSTEM
    );
    assert!(!session.register_builtin(Box::<crate::apps::focus::App>::default(), |_| None));
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Timer(View::Ready)
    ));
    let pause = Gesture::SwipeLeftThreeZones;
    assert_eq!(session.gesture(pause), Effect::Device(Event::Touch(pause)));
    assert_eq!(
        session.input(Input::Touch(Zone::Left)),
        Effect::Device(Event::Touch(Gesture::Tap(Zone::Left)))
    );
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    session.timer(View::Running(24));
    assert!(session.next_frame(NOW).is_none());
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(
        session.scene,
        Scene::Builtin(AppId::FocusTimer, Origin::Apps)
    );
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Timer(View::Running(24))
    ));
    let close = Gesture::DoubleTap(Zone::Right);
    session.set_asleep(true);
    assert_eq!(session.gesture(close), Effect::Device(Event::Touch(close)));
    assert_eq!(
        session.scene,
        Scene::Builtin(AppId::FocusTimer, Origin::Apps)
    );
    session.set_asleep(false);
    assert_eq!(session.gesture(close), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
}

#[test]
fn focus_home_widget_reads_the_same_snapshot_as_the_native_app() {
    use crate::os::home::{Kind, Layout};

    let mut session = Session::default();
    let mut layout = Layout::empty();
    assert!(layout.add(Kind::Focus));
    session.home_layout(layout);
    assert!(session.next_frame(NOW).is_some());
    session.timer(View::Paused(12));
    let Screen::Home(home) = session.next_frame(NOW).unwrap().screen else {
        panic!("expected Home");
    };
    assert_eq!(home.entries[0].detail, "12 min paused");
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Timer(View::Paused(12))
    ));
    session.timer(View::Paused(12));
    assert!(session.next_frame(NOW).is_none());
    session.timer(View::Finished);
    assert_eq!(session.input(Input::Back), Effect::None);
    let Screen::Home(home) = session.next_frame(NOW).unwrap().screen else {
        panic!("expected Home");
    };
    assert_eq!(home.entries[0].detail, "Complete");
}

#[test]
fn trmnl_preferences_keep_the_menu_selection_and_skip_read_only_rows() {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Open)
    );
    let _ = session.input(Input::Connectivity);
    session.trmnl(PlayerUpdate::Preferences {
        source: Source::Local,
        seconds: 900,
        fullscreen: false,
    });
    session.trmnl(PlayerUpdate::Account(AccountStatus::Ready));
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
    assert!(
        info.entries
            .iter()
            .any(|row| row.label == "Playlist source" && row.detail == "Local playlist")
    );
    assert!(
        info.entries
            .iter()
            .any(|row| row.label == "System" && row.detail.starts_with("Simulator"))
    );
}

#[test]
fn trmnl_device_details_are_available_before_cloud_sync_and_after_denial() {
    let mut session = Session::on_device("TRMNL X");
    session.status(DeviceStatus::at(0, 0, Some(72), true));
    session.radio(
        crate::apps::settings::Report::from_line("MINTLEY RADIO WIFI STATE connected 192.0.2.14")
            .unwrap(),
    );
    let _ = session.input(Input::Move(1));
    let _ = session.input(Input::Select);
    let _ = session.input(Input::Connectivity);
    session.trmnl(PlayerUpdate::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    for _ in 0..6 {
        let _ = session.input(Input::Vertical(1));
    }
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::ReadSettings)
    );
    for (state, expected) in [
        (AccountStatus::Loading, "Loading"),
        (AccountStatus::Setup, "optional account sync"),
        (AccountStatus::Restricted, "Allow Internet"),
        (AccountStatus::Failed, "retry"),
    ] {
        session.trmnl(PlayerUpdate::Account(state));
        let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(view.title, "Device information");
        assert!(view.status.contains(expected));
        assert!(
            view.entries
                .iter()
                .any(|r| r.label == "Wi-Fi IP address" && r.detail == "192.0.2.14")
        );
        assert!(
            view.entries
                .iter()
                .any(|r| r.label == "Battery" && r.detail == "72%")
        );
        assert!(
            view.entries
                .iter()
                .any(|r| r.label == "System" && r.detail.starts_with("TRMNL X"))
        );
    }
    session.trmnl(PlayerUpdate::Device(
        crate::apps::trmnl::account::DeviceInfo {
            name: "Study".into(),
            model: "X".into(),
            firmware: String::new(),
            wifi_band: String::new(),
            last_check_in: String::new(),
            refresh_seconds: 900,
        },
    ));
    session.trmnl(PlayerUpdate::Account(AccountStatus::Ready));
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.entries.len(), 9);
    assert!(view.entries.iter().any(|r| r.detail == "Study"));
    assert!(view.entries.iter().all(|r| !r.detail.is_empty()));
    session.status(DeviceStatus::at(0, 0, Some(71), false));
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(
        view.entries
            .iter()
            .any(|r| r.label == "Connect to Wi-Fi" && r.enabled)
    );
    assert!(!view.entries.iter().any(|r| r.detail == "Study"));
    assert!(
        view.entries
            .iter()
            .any(|r| r.label == "Wi-Fi IP address" && r.detail == "Offline")
    );
}

#[test]
fn status_widget_opens_an_overview_refreshes_and_returns_to_the_same_widget() {
    let mut session = Session::on_device("TRMNL X");
    for _ in 0..3 {
        let _ = session.input(Input::Touch(Zone::Right));
    }
    assert_eq!(session.input(Input::Touch(Zone::Center)), Effect::None);
    assert!(session.take_resource_request());
    assert!(!session.take_resource_request());
    let Screen::DeviceStatus(info, usage) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(info.system.starts_with("TRMNL X"));
    assert_eq!(info.ip, "Offline");
    assert_eq!(info.ssh, "Off");
    assert_eq!(usage.len(), 3);
    session.status(DeviceStatus::at(0, 0, None, true));
    let _ = session.next_frame(NOW);
    session.radio(
        crate::apps::settings::Report::from_line("MINTLEY RADIO WIFI STATE connected 192.0.2.14")
            .unwrap(),
    );
    let Screen::DeviceStatus(info, _) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(info.ip, "192.0.2.14");
    let _ = session.input(Input::Touch(Zone::Center));
    assert!(session.take_resource_request());
    let _ = session.input(Input::Touch(Zone::Left));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Home(_)
    ));
    assert_eq!(session.home_focus, 3);
    let _ = session.input(Input::Touch(Zone::Right));
    let _ = session.input(Input::Select);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(view.menu);
    assert_eq!(view.title, "Settings");
}

#[test]
fn trmnl_pairing_shows_the_device_address_failure_and_saved_id() {
    let mut session = Session::default();
    session.status(DeviceStatus::at(0, 0, None, true));
    let _ = session.input(Input::Move(2));
    let _ = session.input(Input::Select);
    let _ = session.input(Input::Connectivity);
    session.trmnl(PlayerUpdate::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    for _ in 0..5 {
        let _ = session.input(Input::Vertical(1));
    }
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Identity)
    );
    for (state, id, label) in [
        (Pairing::Ready, None, "Not paired"),
        (Pairing::UnknownDevice, None, "Not recognized"),
        (Pairing::Linked, Some("ABC123"), "ABC123"),
    ] {
        session.trmnl(PlayerUpdate::Pairing {
            state,
            mac: Some("34:00:00:00:00:01".into()),
            friendly_id: id.map(str::to_owned),
        });
        let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert_eq!(page.entries[1].label, "Device MAC address");
        assert_eq!(page.entries[1].detail, "34:00:00:00:00:01");
        assert_eq!(page.entries[2].detail, label);
        if state == Pairing::Linked {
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
        if state == Pairing::Ready {
            assert_eq!(page.focus, 1);
            assert_eq!(
                session.input(Input::Select),
                Effect::Trmnl(PlayerCommand::Pair)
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
    let _ = session.gesture(Gesture::Hold(Zone::Left));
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
    session.trmnl(PlayerUpdate::Preferences {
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
    use crate::os::resources::{Capacity, Resources};

    let mut session = Session::default();
    assert!(!session.take_resource_request());
    let _ = session.input(Input::Connectivity);
    assert!(session.take_resource_request());
    assert!(!session.take_resource_request());
    let snapshot = Resources {
        ram: Capacity {
            free: 128 * 1024,
            total: 256 * 1024,
        },
        psram: Capacity {
            free: 5 * 1024 * 1024,
            total: 8 * 1024 * 1024,
        },
        storage: Capacity {
            free: 6 * 1024 * 1024,
            total: 9 * 1024 * 1024,
        },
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
        session.trmnl(PlayerUpdate::Preferences {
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
                Effect::Trmnl(PlayerCommand::Next)
            );
            assert!(session.next_frame(NOW).is_none());
            continue;
        }
        assert!(!player.fullscreen);
        assert!(player.message.contains("Connect to Wi-Fi"));
        assert_eq!(player.controls[1], "Connect to Wi-Fi");
        session.radio(crate::apps::settings::Report::Power(
            mintley_api::native::radio::Radio::Wifi,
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
            mintley_api::native::radio::Radio::Wifi,
            true,
            String::new(),
        ));
        session.status(DeviceStatus::at(0, 0, None, true));
        assert_eq!(session.input(Input::Back), Effect::None);
        let frame = session.next_frame(NOW).unwrap();
        assert_eq!(frame.update, FrameUpdate::Clean);
        let Screen::App(player) = frame.screen else {
            panic!()
        };
        assert!(player.fullscreen);
        assert_eq!(
            session.input(Input::Select),
            Effect::Trmnl(PlayerCommand::Next)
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
        Effect::Trmnl(PlayerCommand::ReadSettings)
    );
    session.trmnl(PlayerUpdate::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    for _ in 0..5 {
        let _ = session.input(Input::Move(1));
    }
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Identity)
    );
    session.trmnl(PlayerUpdate::Pairing {
        state: Pairing::Ready,
        mac: None,
        friendly_id: None,
    });
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.entries[0].label, "Connect to Wi-Fi");
    assert_eq!(session.input(Input::Select), Effect::None);
    session.status(DeviceStatus::at(0, 0, None, true));
    assert_eq!(
        session.input(Input::Back),
        Effect::Trmnl(PlayerCommand::ReadSettings)
    );
    let Screen::Settings(page) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(page.title, "Pair with TRMNL");
    assert_eq!(page.entries[0].label, "Pair with website");
    assert_eq!(page.entries[1].detail, "Not shared");
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Pair)
    );
}

fn paired_player(online: bool) -> Session {
    let mut session = Session::default();
    session.status(DeviceStatus::at(0, 0, None, online));
    let _ = session.input(Input::Move(2));
    let _ = session.input(Input::Select);
    let _ = session.input(Input::Connectivity);
    session.trmnl(PlayerUpdate::Pairing {
        state: Pairing::Linked,
        mac: Some("34:00:00:00:00:01".into()),
        friendly_id: Some("ABC123".into()),
    });
    session.trmnl(PlayerUpdate::Preferences {
        source: Source::Cloud,
        seconds: 900,
        fullscreen: false,
    });
    session.trmnl(PlayerUpdate::Account(AccountStatus::Setup));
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
            Effect::Trmnl(PlayerCommand::Identity)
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
    session.trmnl(PlayerUpdate::State(Status::Current));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(_)
    ));

    // The ordinary display check-in can return Identify without a local request.
    session.trmnl(PlayerUpdate::State(Status::Identified));
    let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(player.title, "ABC123");
    assert_eq!(player.message, "TRMNL Friendly ID");
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Center)),
        Effect::Trmnl(PlayerCommand::Next)
    );
    session.trmnl(PlayerUpdate::State(Status::Current));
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
        Effect::Trmnl(PlayerCommand::Special(Special::Identify))
    );
    session.trmnl(PlayerUpdate::State(Status::Identified));
    let Screen::App(player) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(player.title, "ABC123");
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Next)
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
        Effect::Trmnl(PlayerCommand::Special(Special::SendToMe))
    );
    session.trmnl(PlayerUpdate::State(Status::ActionFailed));
    assert_eq!(
        session.input(Input::Select),
        Effect::Trmnl(PlayerCommand::Next)
    );
}

#[test]
fn native_app_registers_and_routes_without_a_core_app_case() {
    use crate::os::home::{Kind, Layout};
    use std::{cell::RefCell, rc::Rc};

    struct Fixture {
        text: String,
    }
    impl super::BuiltinApp for Fixture {
        fn id(&self) -> AppId {
            AppId::User(id("fixture"))
        }
        fn title(&self) -> &str {
            "Fixture app"
        }
        fn open(&mut self) -> Option<BuiltinCommand> {
            Some(BuiltinCommand::Host(1))
        }
        fn input(&mut self, input: Input) -> super::BuiltinAction {
            match input {
                Input::Select => super::BuiltinAction::Command(BuiltinCommand::Host(2)),
                Input::Touch(Zone::Left) => super::BuiltinAction::Close,
                Input::Touch(Zone::Center) => super::BuiltinAction::ConnectWifi,
                Input::Touch(Zone::Right) => super::BuiltinAction::OpenSettings,
                Input::Delete => {
                    super::BuiltinAction::Command(BuiltinCommand::Trmnl(PlayerCommand::Next))
                }
                Input::Group(1) => super::BuiltinAction::Command(BuiltinCommand::Settings(
                    mintley_api::native::settings::Navigation::Ssh(true),
                )),
                _ => super::BuiltinAction::None,
            }
        }
        fn report(&mut self, report: BuiltinReport<'_>) -> bool {
            let BuiltinReport::Text(report) = report else {
                return false;
            };
            if self.text == report {
                return false;
            }
            self.text = report.into();
            true
        }
        fn close(&mut self) -> Option<BuiltinCommand> {
            Some(BuiltinCommand::Host(3))
        }
        fn view(&self, _: &'static str) -> BuiltinView<'_> {
            BuiltinView::App(crate::ui::AppView {
                title: "Fixture app".into(),
                message: &self.text,
                bitmap: None,
                fullscreen: false,
                controls: ["Back", "Run", ""],
            })
        }
    }

    fn apply(session: &mut Session, effect: Effect, expected: u32) {
        assert_eq!(
            effect,
            Effect::BuiltinCommand(AppId::User(id("fixture")), expected)
        );
        let Effect::BuiltinCommand(owner, command) = effect else {
            unreachable!()
        };
        assert!(session.dispatch_builtin(owner, command));
    }

    let commands = Rc::new(RefCell::new(Vec::new()));
    let observed = commands.clone();
    let mut session = Session::default();
    assert!(session.register_builtin(
        Box::new(Fixture {
            text: "ready".into()
        }),
        move |command| {
            observed.borrow_mut().push(command);
            match command {
                1 => Some("opened".into()),
                2 => Some("updated under Settings".into()),
                3 => None,
                _ => panic!("unexpected command"),
            }
        },
    ));
    assert!(!session.register_builtin(
        Box::new(Fixture {
            text: String::new()
        }),
        |_| panic!("duplicate registration replaced the handler"),
    ));
    let other = AppId::User(id("other"));
    assert!(!session.dispatch_builtin(other, 99));
    assert!(!session.builtin_report(other, BuiltinReport::Text("unknown owner")));
    assert!(commands.borrow().is_empty());
    catalog(&mut session, &[]);
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Vertical(1)), Effect::None);
    let open = session.input(Input::Select);
    apply(&mut session, open, 1);
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.message, "opened");
    for input in [
        Input::Touch(Zone::Center),
        Input::Touch(Zone::Right),
        Input::Delete,
        Input::Group(1),
    ] {
        assert_eq!(session.input(input), Effect::None);
        assert_eq!(session.layer, Layer::Foreground);
    }
    assert!(session.wifi_caller.is_none());
    assert!(session.next_frame(NOW).is_none());
    let action = session.input(Input::Select);
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    apply(&mut session, action, 2);
    assert!(session.next_frame(NOW).is_none());
    assert_eq!(session.input(Input::Back), Effect::None);
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.message, "updated under Settings");
    let fixture = AppId::User(id("fixture"));
    assert!(session.builtin_report(fixture, BuiltinReport::Text("deferred report")));
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.message, "deferred report");
    assert!(session.builtin_report(fixture, BuiltinReport::Text("deferred report")));
    assert!(session.next_frame(NOW).is_none());
    let close = session.input(Input::Back);
    apply(&mut session, close, 3);
    assert_eq!(session.input(Input::Delete), Effect::None);
    assert_eq!(session.scene, Scene::Apps);

    assert_eq!(session.input(Input::Back), Effect::None);
    let mut home = Layout::empty();
    assert!(home.add(Kind::Shortcut(id("fixture"))));
    session.home_layout(home);
    let open = session.input(Input::Select);
    apply(&mut session, open, 1);
    assert_eq!(session.scene, Scene::Builtin(fixture, Origin::Home));
    let close = session.input(Input::Touch(Zone::Left));
    apply(&mut session, close, 3);
    assert_eq!(session.scene, Scene::Home);
    assert_eq!(*commands.borrow(), [1, 2, 3, 1, 3]);
}

fn focus_pair_device(session: &mut Session) {
    for input in [
        Input::Connectivity,
        Input::Move(1),
        Input::Select,
        Input::Move(1),
    ] {
        assert_eq!(session.input(input), Effect::None);
    }
}

#[test]
fn bluetooth_comparison_requires_a_new_input_and_ignores_stale_attempts() {
    use crate::apps::settings::{Command, Report as Radio};

    let mut session = Session::on_device("TRMNL X");
    focus_pair_device(&mut session);
    assert_eq!(
        session.input(Input::Select),
        Effect::Radio(Command::StartPairing(1))
    );
    let Screen::App(waiting) = session.next_frame(NOW).unwrap().screen else {
        panic!("expected waiting screen");
    };
    assert!(waiting.message.contains("TRMNL X Mintley"));
    assert_eq!(waiting.controls, ["Cancel", "", ""]);
    assert_eq!(session.input(Input::Select), Effect::None);
    session.radio(Radio::Pairing(2, 654_321));
    session.radio(Radio::PairingEnded(2));
    session.radio(Radio::Pairing(1, 1_000_000));
    assert!(session.next_frame(NOW).is_none());
    session.radio(Radio::Pairing(1, 91));
    assert!(session.requires_fresh_input());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    let Screen::App(compare) = session.next_frame(NOW).unwrap().screen else {
        panic!("expected Numeric Comparison");
    };
    assert_eq!(compare.title, "000091");
    assert_eq!(compare.controls, ["Cancel", "", "Pair"]);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Center)), Effect::None);
    assert_eq!(
        session.gesture(Gesture::DoubleTap(Zone::Right)),
        Effect::None
    );
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Right)),
        Effect::Radio(Command::AnswerPairing(1, true))
    );
    assert_eq!(session.input(Input::Select), Effect::None);
    session.radio(Radio::PairingEnded(2));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(view) if view.title == "Pairing…"
    ));
    session.radio(Radio::PairingEnded(1));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(view) if view.title == "Bluetooth LE"
    ));

    assert_eq!(
        session.input(Input::Select),
        Effect::Radio(Command::StartPairing(2))
    );
    session.radio(Radio::Pairing(1, 123));
    session.radio(Radio::PairingEnded(1));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(view) if view.title == "Pair a device"
    ));
    assert_eq!(
        session.gesture(Gesture::Hold(Zone::Center)),
        Effect::Radio(Command::CancelPairing(2))
    );
}

#[test]
fn bluetooth_comparison_rearms_after_an_alarm_and_disarms_on_sleep() {
    use crate::apps::settings::{Command, Report as Radio};

    let mut session = Session::default();
    session.restore_clock(short_clock_timer());
    session.clock_tick(1_797_120_000_000, NOW);
    focus_pair_device(&mut session);
    assert_eq!(
        session.input(Input::Select),
        Effect::Radio(Command::StartPairing(1))
    );
    session.radio(Radio::Pairing(1, 123_456));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(view) if view.title == "123456"
    ));
    let at = Duration::from_secs(10);
    session.clock_tick(1_797_120_010_000, at);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert_eq!(session.next_frame(at).unwrap().update, FrameUpdate::Alert);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert!(session.requires_fresh_input());
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert!(matches!(
        session.next_frame(at).unwrap().screen,
        Screen::App(view) if view.title == "123456"
    ));
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Left)),
        Effect::Radio(Command::AnswerPairing(1, false))
    );
    assert_eq!(
        session.input(Input::Select),
        Effect::Radio(Command::StartPairing(2))
    );
    session.radio(Radio::Pairing(2, 200_001));
    assert!(matches!(
        session.next_frame(at).unwrap().screen,
        Screen::App(_)
    ));
    assert_eq!(
        session.input(Input::Sleep),
        Effect::Device(Event::ToggleSleep)
    );
    session.set_asleep(true);
    session.radio(Radio::Pairing(2, 300_001));
    session.set_asleep(false);
    assert!(!session.requires_fresh_input());
    assert!(matches!(
        session.next_frame(at).unwrap().screen,
        Screen::Settings(view) if view.title == "Bluetooth LE"
    ));
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
}

#[test]
fn forgetting_bluetooth_pairings_requires_a_rendered_confirmation() {
    use crate::apps::settings::Command;

    let mut session = Session::default();
    focus_pair_device(&mut session);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.requires_fresh_input());
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(view) if view.controls == ["Cancel", "", "Forget"]
    ));
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert!(!session.requires_fresh_input());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Right)),
        Effect::Radio(Command::ForgetPairings)
    );
}

#[test]
fn permission_requires_visible_prompt_and_maps_each_deliberate_choice() {
    use crate::os::permissions::{Choice, Permission, Prompt, Scope};
    for (input, choice) in [
        (Input::Touch(Zone::Left), Choice::Deny),
        (Input::Touch(Zone::Center), Choice::WhileOpen),
        (Input::Touch(Zone::Right), Choice::Always),
        (Input::Back, Choice::Back),
    ] {
        let mut session = notes_card();
        run_guest(session.input(Input::Select), "notes");
        let prompt = Prompt {
            token: 42,
            app: AppId::User(id("notes")),
            permission: Permission::DeviceInformation,
            scope: Scope::AppId,
        };
        assert!(session.permission(prompt));
        assert!(session.requires_fresh_input());
        assert_eq!(session.input(input), Effect::None);
        let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
            panic!()
        };
        assert!(view.message.contains("app-specific identifier"));
        assert_eq!(view.controls, ["Deny", "While open", "Always allow"]);
        assert_eq!(session.input(input), Effect::Answer(42, choice));
        assert!(!session.requires_fresh_input());
        assert!(session.next_frame(NOW).is_some());
    }
}

#[test]
fn settings_overlay_rejects_guest_prompts_and_returns_to_the_same_guest_page() {
    use crate::os::permissions::{Permission, Prompt, Scope};

    let mut session = notes_card();
    let launch = run_guest(session.input(Input::Select), "notes");
    session.guest_page(
        launch,
        Box::new(Page::new("Notes", "Retained page").unwrap()),
    );
    assert_eq!(session.guest_foreground(), Some(launch.id));

    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    assert_eq!(session.guest_foreground(), None);
    let prompt = Prompt {
        token: 42,
        app: AppId::User(launch.id),
        permission: Permission::DeviceInformation,
        scope: Scope::AppId,
    };
    assert!(!session.permission(prompt));
    assert_eq!(session.guest_launch(), Some(launch));

    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.guest_foreground(), Some(launch.id));
    assert!(matches!(session.next_frame(NOW).unwrap().screen,
        Screen::App(view) if view.title == "Notes" && view.message == "Retained page"));
    assert!(session.permission(Prompt {
        token: 43,
        ..prompt
    }));
}

#[test]
fn settings_overlay_returns_to_the_same_apps_selection() {
    let mut session = notes_card();
    let focus = session.launcher.app_focus();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    assert_eq!(session.input(Input::Back), Effect::None);
    assert!(matches!(session.next_frame(NOW).unwrap().screen,
        Screen::Apps(view) if view.focus == focus && view.entries[focus as usize].label == "Notes"));
}

#[test]
fn typed_permissions_keep_device_scopes_bound_to_their_owners() {
    use crate::os::permissions::{Permission, Prompt, Scope};

    let mut guest = notes_card();
    run_guest(guest.input(Input::Select), "notes");
    let guest_prompt = Prompt {
        token: 42,
        app: AppId::User(id("notes")),
        permission: Permission::DeviceInformation,
        scope: Scope::TrmnlCloud,
    };
    assert!(!guest.permission(guest_prompt));
    assert!(guest.permission(Prompt {
        scope: Scope::Battery,
        ..guest_prompt
    }));

    let mut trmnl = Session::on_device("TRMNL X");
    trmnl.startup(Some(AppId::Trmnl));
    assert_eq!(trmnl.boot(), Effect::Trmnl(PlayerCommand::Open));
    let player_prompt = Prompt {
        token: 43 | (1 << 63),
        app: AppId::Trmnl,
        permission: Permission::DeviceInformation,
        scope: Scope::Battery,
    };
    assert!(!trmnl.permission(player_prompt));
    assert!(trmnl.permission(Prompt {
        scope: Scope::TrmnlCloud,
        ..player_prompt
    }));
}

#[test]
fn expired_consent_closes_only_its_own_prompt() {
    use crate::os::permissions::{Permission, Prompt, Scope};
    let mut session = notes_card();
    run_guest(session.input(Input::Select), "notes");
    assert!(session.permission(Prompt {
        token: 43,
        app: AppId::User(id("notes")),
        permission: Permission::Notifications,
        scope: Scope::App,
    }));
    session.next_frame(NOW).unwrap();
    session.dismiss_permission(Prompt::dismissed("MINTLEY DISMISS_PERMISSION 42").unwrap());
    assert!(session.permission.is_some());
    session.dismiss_permission(43);
    assert!(session.permission.is_none());
    assert_eq!(session.next_frame(NOW).unwrap().update, FrameUpdate::Scene);
}

#[test]
fn permission_never_grants_after_the_requesting_app_disappears() {
    use crate::os::permissions::{Choice, Permission, Prompt, Scope};
    let mut session = notes_card();
    run_guest(session.input(Input::Select), "notes");
    let prompt = Prompt {
        token: 9,
        app: AppId::User(id("notes")),
        permission: Permission::Notifications,
        scope: Scope::App,
    };
    assert!(session.permission(prompt));
    assert!(session.next_frame(NOW).is_some());
    catalog(&mut session, &[]);
    assert_eq!(
        session.input(Input::Touch(Zone::Right)),
        Effect::Answer(9, Choice::Back)
    );
    assert!(!session.permission(prompt));
}

fn inspect_trmnl_permissions() -> Session {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..5 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.title, "Apps");
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::InspectAccess(AppId::Trmnl)
    );
    session
}

fn trmnl_summary(
    permission: crate::os::permissions::Permission,
) -> crate::os::permissions::Summary {
    use crate::os::permissions::{Scope, Summary};
    Summary {
        app: AppId::Trmnl,
        token: 17,
        declared: permission.bit(),
        denied: 0,
        while_open: 0,
        always: 0,
        running: false,
        scopes: [Scope::App; 8],
    }
}

#[test]
fn permission_settings_inspects_changes_and_resets_to_ask() {
    use crate::os::permissions::{Choice, Permission};
    let mut session = inspect_trmnl_permissions();
    let mut summary = trmnl_summary(Permission::Internet);
    summary.always = Permission::Internet.bit();
    assert!(session.access(summary));
    assert!(!session.access(summary));
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::ChangeAccess(17, Permission::Internet, None)
    );
    assert_eq!(session.input(Input::Select), Effect::None);
    summary.token = 18;
    summary.always = 0;
    assert!(session.access(summary));
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::ChangeAccess(18, Permission::Internet, Some(Choice::WhileOpen))
    );
}

#[test]
fn permission_settings_cannot_grant_an_unselected_resource() {
    use crate::os::permissions::{Choice, Permission, Scope};
    let mut session = inspect_trmnl_permissions();
    let mut summary = trmnl_summary(Permission::DeviceInformation);
    summary.scopes[Permission::DeviceInformation as usize] = Scope::TrmnlCloud;
    assert!(session.access(summary));
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(view.status.contains("Choose a resource"));
    for _ in 0..3 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None); // newly selected row must be drawn
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::InspectAccess(AppId::Trmnl)
    );
    summary.token = 22;
    summary.denied = Permission::DeviceInformation.bit();
    assert!(session.access(summary));
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(view.status.contains("TRMNL Cloud"));
    for _ in 0..3 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::ChangeAccess(22, Permission::DeviceInformation, Some(Choice::WhileOpen))
    );
}

#[test]
fn permission_settings_cancel_when_an_installed_app_is_removed() {
    use crate::os::permissions::Permission;
    let mut session = Session::default();
    catalog(&mut session, &["notes"]);
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..5 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    for _ in 0..2 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::InspectAccess(AppId::User(id("notes")))
    );
    let mut summary = trmnl_summary(Permission::Internet);
    summary.app = AppId::User(id("notes"));
    assert!(session.access(summary));
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    catalog(&mut session, &[]);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(!session.access(summary));
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.title, "Apps");
}

#[test]
fn startup_boots_once_and_falls_back_when_missing_or_failed() {
    use crate::os::apps::Failure;
    let mut missing = Session::default();
    missing.startup(Some(AppId::User(id("missing"))));
    assert_eq!(missing.boot(), Effect::None);
    assert_eq!(missing.scene, Scene::Home);
    catalog(&mut missing, &["missing"]);
    assert_eq!(missing.boot(), Effect::None);

    let mut guest = Session::default();
    catalog(&mut guest, &["notes"]);
    guest.startup(Some(AppId::User(id("notes"))));
    let launch = run_guest(guest.boot(), "notes");
    assert_eq!(guest.boot(), Effect::None);
    guest.guest_report(launch, GuestReport::Fault(Failure::Trap));
    assert_eq!(guest.scene, Scene::Home);
    assert!(guest.guest_launch().is_none());
    assert!(guest.launcher.can_open());

    let mut no_page = Session::default();
    catalog(&mut no_page, &["notes"]);
    no_page.startup(Some(AppId::User(id("notes"))));
    let launch = run_guest(no_page.boot(), "notes");
    no_page.guest_report(launch, GuestReport::Result(0));
    assert_eq!(no_page.scene, Scene::Home);

    let mut removed = Session::default();
    catalog(&mut removed, &["notes"]);
    removed.startup(Some(AppId::User(id("notes"))));
    let launch = run_guest(removed.boot(), "notes");
    catalog(&mut removed, &[]);
    removed.guest_report(launch, GuestReport::Result(0));
    assert_eq!(removed.scene, Scene::Home);
    assert!(removed.boot_pending.is_none());
    assert!(removed.guest_launch().is_none());
    assert_eq!(removed.launcher.status(), "Startup app unavailable");

    let mut trmnl = Session::default();
    trmnl.set_available(false);
    trmnl.startup(Some(AppId::Trmnl));
    assert_eq!(trmnl.boot(), Effect::None);
    assert_eq!(trmnl.scene, Scene::Home);
}

#[test]
fn startup_picker_saves_without_launching_and_restores_settings_focus() {
    let mut session = Session::default();
    catalog(&mut session, &["notes"]);
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..6 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.title, "Start on");
    for _ in 0..3 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(
        session.input(Input::Select),
        Effect::SetStartup(Some(AppId::Trmnl))
    );
    assert_eq!(session.scene, Scene::Home);
    assert_eq!(session.startup, None); // The host confirms only after persistence.
    session.startup(Some(AppId::Trmnl));
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(
        view.controls
            .iter()
            .any(|row| row.label == "Start on" && row.detail == "TRMNL")
    );
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.title, "Start on");
    assert!(view.entries.iter().any(|row| row.label == "Clock"));
    assert!(view.entries.iter().any(|row| row.label == "Notes"));
    assert_eq!(session.input(Input::Back), Effect::None);
}

#[test]
fn startup_home_timer_clock_and_settings_do_not_need_the_app_runtime() {
    let mut home = Session::default();
    home.startup(None);
    assert_eq!(home.boot(), Effect::None);
    assert_eq!(home.scene, Scene::Home);
    let mut timer = Session::default();
    timer.startup(Some(AppId::FocusTimer));
    assert_eq!(timer.boot(), Effect::None);
    assert_eq!(timer.scene, Scene::Builtin(AppId::FocusTimer, Origin::Home));
    let mut clock = Session::default();
    clock.startup(Some(AppId::Clock));
    assert_eq!(clock.boot(), Effect::None);
    assert_eq!(clock.scene, Scene::Builtin(AppId::Clock, Origin::Home));
    assert!(matches!(
        clock.next_frame(NOW).unwrap().screen,
        Screen::Clock(_)
    ));
    assert_eq!(clock.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(clock.scene, Scene::Home);

    let mut settings = Session::default();
    settings.startup(Some(AppId::Settings));
    assert_eq!(settings.boot(), Effect::None);
    assert_eq!(settings.scene, Scene::Home);
    assert!(matches!(
        settings.next_frame(NOW).unwrap().screen,
        Screen::Settings(_)
    ));
    assert_eq!(settings.input(Input::Back), Effect::None);
    assert!(matches!(
        settings.next_frame(NOW).unwrap().screen,
        Screen::Home(_)
    ));
}

#[test]
fn startup_opens_registered_builtin_and_keeps_successful_guest() {
    struct Fixture;
    impl super::BuiltinApp for Fixture {
        fn id(&self) -> AppId {
            AppId::User(id("fixture"))
        }
        fn title(&self) -> &str {
            "Fixture"
        }
        fn open(&mut self) -> Option<BuiltinCommand> {
            Some(BuiltinCommand::Host(12))
        }
        fn input(&mut self, _: Input) -> super::BuiltinAction {
            super::BuiltinAction::None
        }
        fn report(&mut self, _: BuiltinReport<'_>) -> bool {
            false
        }
        fn view(&self, _: &'static str) -> BuiltinView<'_> {
            BuiltinView::App(crate::ui::AppView {
                title: "Fixture".into(),
                message: "Ready",
                bitmap: None,
                fullscreen: false,
                controls: ["", "", ""],
            })
        }
    }
    let mut native = Session::default();
    assert!(native.register_builtin(Box::new(Fixture), |command| {
        assert_eq!(command, 12);
        None
    }));
    let fixture = AppId::User(id("fixture"));
    native.startup(Some(fixture));
    assert_eq!(native.boot(), Effect::BuiltinCommand(fixture, 12));
    assert!(native.dispatch_builtin(fixture, 12));
    assert_eq!(native.scene, Scene::Builtin(fixture, Origin::Home));
    assert_eq!(native.input(Input::Back), Effect::None);
    assert_eq!(native.scene, Scene::Home);

    let mut guest = Session::default();
    catalog(&mut guest, &["notes"]);
    guest.startup(Some(AppId::User(id("notes"))));
    let launch = run_guest(guest.boot(), "notes");
    for report in [
        Report::Running,
        Report::Result(0),
        Report::Fault(Failure::Trap),
        Report::Rejected(Failure::Storage),
    ] {
        guest.app(report);
        assert_eq!(guest.boot_pending, Some(launch));
        assert_eq!(guest.guest_launch(), Some(launch));
    }
    guest.guest_page(launch, Box::new(Page::new("Notes", "Ready").unwrap()));
    guest.guest_report(launch, GuestReport::Result(0));
    assert_eq!(guest.scene, Scene::Guest(launch));
    assert!(guest.boot_pending.is_none());
}

#[test]
fn home_widgets_can_be_edited_and_empty_home_keeps_escape_hatches() {
    use crate::os::home::{Kind, Layout};
    let mut session = Session::default();
    let mut initial = Layout::empty();
    assert!(initial.add(Kind::Focus));
    assert!(initial.add(Kind::Apps));
    session.home_layout(initial);
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..7 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    for _ in 0..3 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert!(session.next_frame(NOW).is_some());
    let Effect::SetHome(wide) = session.input(Input::Select) else {
        panic!()
    };
    assert!(wide.get(0).unwrap().wide);
    session.home_layout(wide);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(-1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    let Effect::SetHome(reordered) = session.input(Input::Select) else {
        panic!()
    };
    assert_eq!(reordered.get(1).unwrap().kind, Kind::Focus);
    session.home_layout(reordered);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    let Effect::SetHome(removed) = session.input(Input::Select) else {
        panic!()
    };
    assert_eq!(removed.len(), 1);
    session.home_layout(removed);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::None);
    session.home_layout(Layout::empty());
    assert_eq!(session.scene, Scene::Home);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.layer, Layer::HomeEditor);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.layer, Layer::Foreground);
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.gesture(Gesture::Hold(Zone::Left)), Effect::None);
    assert_eq!(session.layer, Layer::SETTINGS);
}

#[test]
fn ssh_setup_is_explicit_and_drops_transient_code_on_exit_or_sleep() {
    use crate::os::ssh::State;
    let mut session = Session::default();
    session.ssh_setup("X".repeat(4));
    assert!(session.ssh_code.is_none());
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    session.ssh_status(State::NeedsKey);
    for _ in 0..8 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::SetupSsh);
    session.ssh_setup("X".repeat(4));
    assert!(session.ssh_code.is_some());
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::SshSetup(_)
    ));
    assert_eq!(session.input(Input::Back), Effect::None);
    assert!(session.ssh_code.is_none());
    assert_eq!(session.input(Input::Select), Effect::SetupSsh);
    session.ssh_setup("X".repeat(4));
    session.set_asleep(true);
    assert!(session.ssh_code.is_none());
    assert_eq!(session.layer, Layer::SETTINGS);
    session.set_asleep(false);
    assert_eq!(session.input(Input::Select), Effect::SetupSsh);
    session.ssh_setup("X".repeat(4));
    session.ssh_status(State::Failed);
    assert!(session.ssh_code.is_none());
    assert_eq!(session.layer, Layer::SETTINGS);
}

#[test]
fn ssh_is_off_by_default_and_unavailable_in_native_mode() {
    use crate::os::ssh::State;
    let mut session = Session::default();
    assert_eq!(session.settings().ssh_state, State::Off);
    session.set_available(false);
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    let ssh = view
        .controls
        .iter()
        .find(|row| row.label == "Remote shell (SSH)")
        .unwrap();
    assert!(!ssh.enabled);
}

#[test]
fn ssh_password_reset_requires_a_fresh_visible_confirmation() {
    use crate::os::ssh::State;
    let mut session = Session::default();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..9 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    let Screen::App(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(view.message.contains("old password"));
    assert!(view.message.contains("keys remain unchanged"));
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::SetupSsh);
    assert!(session.ssh_setup_visible());
    session.ssh_setup("X".repeat(4));
    assert_eq!(session.input(Input::Sleep), Effect::None);
    assert!(!session.ssh_setup_visible());
    assert!(session.ssh_code.is_none());
    assert_eq!(session.next_frame(NOW).unwrap().update, FrameUpdate::Scene);

    let mut running = Session::default();
    running.ssh_status(State::On);
    assert_eq!(running.input(Input::Connectivity), Effect::None);
    for _ in 0..8 {
        assert_eq!(running.input(Input::Move(1)), Effect::None);
    }
    let Screen::Settings(view) = running.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    let reset = view
        .controls
        .iter()
        .find(|row| row.label == "Reset SSH password")
        .unwrap();
    assert!(!reset.enabled);
    assert_eq!(reset.detail, "Stop SSH first");
}

#[test]
fn home_editor_adds_focus_and_restores_the_default_layout() {
    use crate::os::home::{Kind, Layout};
    let mut session = Session::default();
    session.home_layout(Layout::empty());
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..7 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Move(1)), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    for _ in 0..2 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert!(session.next_frame(NOW).is_some());
    let Effect::SetHome(added) = session.input(Input::Select) else {
        panic!()
    };
    assert_eq!(added.position(Kind::Focus), Some(0));
    session.home_layout(added);
    assert!(session.next_frame(NOW).is_some());
    for _ in 0..3 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert!(session.next_frame(NOW).is_some());
    let Effect::SetHome(reset) = session.input(Input::Select) else {
        panic!()
    };
    assert_eq!(reset, Layout::default());
}

#[test]
fn access_can_stop_a_running_service_only_from_a_fresh_summary() {
    use crate::os::permissions::Permission;
    let mut session = inspect_trmnl_permissions();
    let mut summary = trmnl_summary(Permission::Internet);
    summary.running = true;
    assert!(session.access(summary));
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(
        view.entries
            .iter()
            .any(|entry| entry.label == "Stop service" && entry.detail == "Running or scheduled")
    );
    for _ in 0..2 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.next_frame(NOW).is_some());
    assert_eq!(session.input(Input::Select), Effect::StopService(17));
    assert_eq!(session.input(Input::Select), Effect::None);
    summary.token = 18;
    summary.running = false;
    assert!(session.access(summary));
    let Screen::Settings(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert!(
        !view
            .entries
            .iter()
            .any(|entry| entry.label == "Stop service")
    );
}

#[test]
fn ssh_switch_requests_enable_and_disable_without_persisting_state() {
    use crate::os::ssh::State;
    let mut session = Session::default();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..8 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::SetSsh(true));
    session.ssh_status(State::Starting);
    assert_eq!(session.input(Input::Select), Effect::SetSsh(false));
    session.ssh_status(State::On);
    assert_eq!(session.input(Input::Select), Effect::SetSsh(false));
    session.ssh_status(State::Off);
    assert_eq!(session.input(Input::Select), Effect::SetSsh(true));
}

#[test]
fn sleep_shortcut_remains_available_in_widget_editor() {
    let mut session = Session::default();
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    for _ in 0..7 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(
        session.input(Input::Sleep),
        Effect::Device(crate::os::runtime::Event::ToggleSleep)
    );
}

#[test]
fn home_widgets_show_overflow_pages_and_keep_focus_across_reorder() {
    use crate::os::home::{Kind, Layout};
    let mut layout = Layout::empty();
    for kind in [Kind::Clock, Kind::Focus, Kind::Apps, Kind::Settings] {
        assert!(layout.add(kind));
        assert!(layout.resize(layout.len() - 1));
    }
    let mut session = Session::default();
    session.home_layout(layout);
    for _ in 0..3 {
        assert_eq!(session.input(Input::Move(1)), Effect::None);
    }
    let Screen::Home(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!((view.page, view.pages), (2, 2));
    assert_eq!(view.entries.len(), 1);
    assert_eq!(view.entries[0].label, "Settings");
    assert!(layout.move_to(3, 0));
    session.home_layout(layout);
    let Screen::Home(view) = session.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(view.page, 1);
    assert_eq!(
        view.entries
            .iter()
            .find(|entry| entry.action == view.focus)
            .unwrap()
            .label,
        "Settings"
    );
}

fn short_clock_timer() -> crate::apps::clock::State {
    let mut session = Session::default();
    session.clock_tick(1_797_120_000_000, NOW);
    for input in [
        Input::Select,
        Input::Move(1),
        Input::Move(1),
        Input::Select,
        Input::Move(-1),
        Input::Move(-1),
        Input::Select,
    ] {
        assert_eq!(session.input(input), Effect::None);
    }
    assert_eq!(session.clock_deadline(), Some(1_797_120_010_000));
    session.take_clock_save().unwrap()
}

#[test]
fn native_clock_uses_the_system_format_and_updates_visible_digits_in_place() {
    let mut session = apps(&[]);
    let start = 1_797_120_000_000 + 13 * 60 * 60_000;
    session.set_twelve_hour(true);
    session.status(DeviceStatus::at(start, 0, None, false));
    session.clock_tick(start, NOW);
    assert_eq!(session.input(Input::Move(-1)), Effect::None);
    assert_eq!(session.launcher.focused_app(), AppId::Clock);
    assert_eq!(session.input(Input::Delete), Effect::None);
    assert_eq!(session.input(Input::Select), Effect::None);
    assert!(session.navigating());
    let frame = session.next_frame(NOW).unwrap();
    assert!(frame.time_format.twelve_hour);
    assert!(matches!(frame.screen, Screen::Clock(view) if view.digits == "01:00 PM"));

    let elapsed = Duration::from_secs(60);
    session.status(DeviceStatus::at(start + 60_000, 0, None, false));
    session.clock_tick(start + 60_000, elapsed);
    let frame = session.next_frame(elapsed).unwrap();
    assert_eq!(frame.update, FrameUpdate::Widgets);
    assert!(!frame.status_only);
    assert!(matches!(frame.screen, Screen::Clock(view) if view.digits == "01:01 PM"));

    assert_eq!(session.input(Input::Select), Effect::None);
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Builtin(AppId::Clock, Origin::Apps));
    assert_eq!(session.input(Input::Back), Effect::None);
    assert_eq!(session.scene, Scene::Apps);
}

#[test]
fn daily_alarm_repeats_until_answered_without_writes_or_catchup_bursts() {
    let mut session = Session::default();
    session.set_twelve_hour(true);
    session.restore_clock(
        crate::apps::clock::State::parse("1,0,300,0,0,420,1,0,480,0,0,540,0,0,0,0,0,0").unwrap(),
    );
    let start = 1_797_120_000_000 + 420 * 60_000;
    let tick = |session: &mut Session, ms: u64| {
        session.status(DeviceStatus::at(start + ms, 0, None, false));
        session.clock_tick(start + ms, Duration::from_millis(ms));
    };
    tick(&mut session, 0);
    assert!(session.requires_fresh_input());
    let first = session.next_frame(NOW).unwrap();
    assert_eq!(first.update, FrameUpdate::Alert);
    assert!(matches!(first.screen, Screen::Clock(v) if v.alert && v.digits == "07:00 AM"));
    assert!(session.take_clock_save().is_some());
    for (ms, due) in [
        (4_999, false),
        (5_000, true),
        (10_000, true),
        (27_000, true),
    ] {
        tick(&mut session, ms);
        assert!(!session.requires_fresh_input());
        let elapsed = Duration::from_millis(ms);
        let update = session.next_frame(elapsed).map(|frame| frame.update);
        assert_eq!(update, due.then_some(FrameUpdate::Alert));
        assert!(session.next_frame(elapsed).is_none());
        assert!(session.take_clock_save().is_none());
        assert_eq!(
            session.clock_deadline(),
            Some(start + if due { ms + 5000 } else { 5000 })
        );
    }

    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert_eq!(session.clock_deadline(), Some(start + 327_000));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Home(_)
    ));
    tick(&mut session, 32_000);
    assert!(session.next_frame(NOW).is_none());
    for ms in [327_000, 332_000] {
        tick(&mut session, ms);
        assert_eq!(session.next_frame(NOW).unwrap().update, FrameUpdate::Alert);
    }
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::Home(_)
    ));
    assert!(session.clock_deadline().unwrap() > start + 337_000);
    tick(&mut session, 337_000);
    assert!(session.next_frame(NOW).is_none());
}

#[test]
fn background_clock_wakes_once_and_requires_a_new_tap_for_each_alert() {
    let mut session = Session::default();
    session.restore_clock(short_clock_timer());
    session.clock_tick(1_797_120_000_000, NOW);
    session.set_asleep(true);
    let at = Duration::from_secs(10);
    assert!(session.clock_tick(1_797_120_010_000, at));
    assert!(!session.clock_tick(1_797_120_010_000, at));
    assert!(session.next_frame(at).is_none());
    session.set_asleep(false);
    assert!(session.requires_fresh_input());
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    let frame = session.next_frame(at).unwrap();
    assert_eq!(frame.update, FrameUpdate::Alert);
    assert!(
        matches!(frame.screen,Screen::Clock(v) if v.alert && v.controls==["Snooze 5 min","","Dismiss"])
    );
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    session.status(DeviceStatus::at(1_797_120_060_000, 0, None, true));
    session.clock_tick(1_797_120_060_000, Duration::from_secs(60));
    assert!(session.next_frame(Duration::from_secs(60)).is_none());
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    assert_eq!(session.clock_deadline(), Some(1_797_120_360_000));
    assert!(matches!(
        session.next_frame(at).unwrap().screen,
        Screen::Home(_)
    ));
    session.clock_tick(1_797_120_360_000, Duration::from_secs(360));
    assert_eq!(session.next_frame(at).unwrap().update, FrameUpdate::Alert);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert_eq!(session.clock_deadline(), None);
    assert!(matches!(
        session.next_frame(at).unwrap().screen,
        Screen::Home(_)
    ));
}

#[test]
fn clock_dismissal_cannot_grant_a_covered_permission() {
    use crate::os::permissions::{Choice, Permission, Prompt, Scope};
    let mut session = notes_card();
    run_guest(session.input(Input::Select), "notes");
    session.restore_clock(short_clock_timer());
    session.clock_tick(1_797_120_000_000, NOW);
    assert!(session.permission(Prompt {
        token: 77,
        app: AppId::User(id("notes")),
        permission: Permission::DeviceInformation,
        scope: Scope::AppId
    }));
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(_)
    ));
    session.clock_tick(1_797_120_010_000, Duration::from_secs(10));
    assert_eq!(session.guest_foreground(), None);
    assert_eq!(session.next_frame(NOW).unwrap().update, FrameUpdate::Alert);
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert_eq!(session.guest_foreground(), Some(id("notes")));
    assert_eq!(session.gesture(Gesture::Tap(Zone::Right)), Effect::None);
    assert!(matches!(
        session.next_frame(NOW).unwrap().screen,
        Screen::App(_)
    ));
    assert_eq!(
        session.gesture(Gesture::Tap(Zone::Left)),
        Effect::Answer(77, Choice::Deny)
    );
}

#[test]
fn manual_alarm_time_is_one_tap_from_the_tab_and_uses_the_physical_touchbar() {
    let mut s = Session::default();
    let now = 1_797_120_000_000;
    s.status(DeviceStatus::at(now, 0, None, false));
    s.clock_tick(now, Duration::ZERO);
    let mut tap = |gesture| assert_eq!(s.gesture(gesture), Effect::None);
    tap(Gesture::Tap(Zone::Center));
    tap(Gesture::Tap(Zone::Right));
    tap(Gesture::SwipeRight);
    tap(Gesture::Tap(Zone::Center));
    assert!(s.editing_alarm());
    let Screen::Clock(hours) = s.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(hours.digits, "08:00");
    assert_eq!(hours.field, Some(0));
    // Set alarm 2 to 09:29 and verify that no edits persist before Save.
    for gesture in [
        Gesture::Tap(Zone::Right),
        Gesture::Tap(Zone::Center),
        Gesture::SwipeRight,
        Gesture::SwipeRight,
        Gesture::SwipeRight,
        Gesture::Tap(Zone::Left),
    ] {
        assert_eq!(s.gesture(gesture), Effect::None);
    }
    let Screen::Clock(minutes) = s.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(minutes.field, Some(1));
    assert_eq!(minutes.digits, "09:29");
    assert_eq!(s.take_clock_save(), None);
    assert_eq!(s.gesture(Gesture::Tap(Zone::Center)), Effect::None);
    assert!(!s.editing_alarm());
    assert!(s.take_clock_save().is_some());
    assert!(s.clock_deadline().is_some());
    for gesture in [
        Gesture::Tap(Zone::Center),
        Gesture::Tap(Zone::Right),
        Gesture::Hold(Zone::Center),
    ] {
        assert_eq!(s.gesture(gesture), Effect::None);
    }
    let Screen::Clock(saved) = s.next_frame(NOW).unwrap().screen else {
        panic!()
    };
    assert_eq!(saved.digits, "09:29");
    assert_eq!(saved.controls[1], "Set time");
    assert_eq!(s.take_clock_save(), None);
    assert_eq!(s.gesture(Gesture::Hold(Zone::Left)), Effect::None);
    assert_eq!(s.clock_deadline(), None);
}
