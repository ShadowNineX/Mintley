//! Opt-in end-to-end test. No window, account provisioning, or personal flash.

#[path = "sensor_clock.rs"]
mod sensor_clock;

use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use mintley::os::session::{Effect, Frame, Session};
use mintley::os::{
    navigation::NavigationInput as Input,
    timer::View as FocusView,
    touch::{Gesture, Zone},
};
use mintley::ui::Screen;

use crate::{emulator::Emulator, target::Target};

#[test]
#[ignore = "requires a built ESP image and esp-emu under Linux or WSL"]
fn clock_in_firmware() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let relative = format!("target/esp32s3/clock-test-{}", std::process::id());
    let directory = root.join(&relative);
    fs::create_dir(&directory).unwrap();
    let mut command = if cfg!(windows) {
        let mut wsl = Command::new("wsl");
        wsl.args(["--exec", "env"]);
        wsl
    } else {
        Command::new("env")
    };
    command
        .current_dir(root)
        .arg(format!("MINTLEY_ESP_STATE={relative}/test.bin"))
        .args(["bash", "firmware/run.sh", "--timeout", "45s"]);
    let mut target = Target::Esp(Emulator::spawn(&mut command, Vec::new(), Vec::new()).unwrap());
    let mut session = Session::default();
    let start = Instant::now();
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64
    };
    let wait_for = |target: &mut Target, session: &mut Session, ready: fn(&Screen<'_>) -> bool| {
        loop {
            let elapsed = start.elapsed();
            assert!(
                elapsed < Duration::from_secs(40),
                "timed out waiting for the firmware view"
            );
            target.poll(session, now(), elapsed).unwrap();
            target.save_clock(session);
            if let Some(frame) = session.next_frame(elapsed)
                && frame.status.minute.is_some()
                && frame.status.local_day.is_some()
                && ready(&frame.screen)
            {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
    };
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Home(home) if home.app_count == 4),
    );
    let open_apps = session.gesture(Gesture::Hold(Zone::Center));
    assert!(target.apply(&mut session, 0, open_apps).unwrap());
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Apps(view) if view.entries[view.focus as usize].label == "Focus timer"),
    );
    assert_eq!(session.input(Input::Select), Effect::None);
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Timer(FocusView::Ready))
    });
    let start_focus = session.gesture(Gesture::Tap(Zone::Left));
    assert!(target.apply(&mut session, now(), start_focus).unwrap());
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Timer(FocusView::Running(25)))
    });
    for (gesture, asleep) in [
        (Gesture::Hold(Zone::Center), true),
        (Gesture::Tap(Zone::Right), false),
    ] {
        let effect = session.gesture(gesture);
        assert!(target.apply(&mut session, now(), effect).unwrap());
        while session.is_asleep() != asleep {
            assert!(start.elapsed() < Duration::from_secs(30));
            target.poll(&mut session, now(), start.elapsed()).unwrap();
            thread::sleep(Duration::from_millis(10));
        }
    }
    // The wake tap leaves the running timer intact. A new gesture pauses it.
    let pause_focus = session.gesture(Gesture::DoubleTap(Zone::Center));
    assert!(target.apply(&mut session, now(), pause_focus).unwrap());
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Timer(FocusView::Paused(25)))
    });
    assert_eq!(
        session.gesture(Gesture::DoubleTap(Zone::Right)),
        Effect::None
    );
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Apps(view) if view.entries[view.focus as usize].label == "Focus timer"),
    );
    let move_to_clock = session.input(Input::Vertical(1));
    assert!(target.apply(&mut session, 0, move_to_clock).unwrap());
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Apps(view)
            if view.entries.len() == 4 && view.entries.iter().all(|tile| tile.system)
                && view.entries[view.focus as usize].label == "Clock")
    });
    assert_eq!(session.input(Input::Select), Effect::None);
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Clock(view) if view.digits != "--:--" && view.rows[0].1 != "--:--"),
    );
    assert_eq!(session.input(Input::Select), Effect::None);
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Clock(view) if view.controls[1] == "Done"),
    );
    assert_eq!(session.input(Input::Connectivity), Effect::None);
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Settings(view) if view.title == "Settings"),
    );
    // The last three controls from Wi-Fi are Back, Hostname and Time format.
    assert_eq!(session.input(Input::Move(-3)), Effect::None);
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Settings(view) if view.controls.iter().any(|row|
            row.action == view.focus && row.label == "Time format" && row.detail == "24-hour"))
    });
    let change_format = session.input(Input::Select);
    assert_eq!(change_format, Effect::SetTwelveHour(true));
    assert!(target.apply(&mut session, now(), change_format).unwrap());
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Settings(view) if view.controls.iter().any(|row|
            row.action == view.focus && row.label == "Time format" && row.detail == "12-hour"))
    });
    assert_eq!(session.input(Input::Back), Effect::None);
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Clock(view) if view.controls[1] == "Done"
            && (view.digits.ends_with(" AM") || view.digits.ends_with(" PM")))
    });
    // The first Back closes World Clock. The second leaves the app.
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Clock(view) if view.controls[1] == "World clock"),
    );
    assert_eq!(session.gesture(Gesture::Hold(Zone::Center)), Effect::None);
    assert_eq!(session.input(Input::Delete), Effect::None);
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Apps(view)
            if view.entries[view.focus as usize].label == "Clock" && !view.can_remove)
    });
    // Start the ten-second preset, then leave Clock and open Focus.
    for input in [
        Input::Select,
        Input::Move(1),
        Input::Move(1),
        Input::Select,
        Input::Move(-1),
        Input::Move(-1),
        Input::Select,
        Input::Back,
        Input::Back,
    ] {
        assert_eq!(session.input(input), Effect::None);
    }
    target.save_clock(&mut session);
    assert!(session.clock_deadline().is_some());
    assert_eq!(session.input(Input::Vertical(-1)), Effect::None);
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Apps(view) if view.entries[view.focus as usize].label == "Focus timer"),
    );
    assert_eq!(session.input(Input::Select), Effect::None);
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Timer(FocusView::Paused(25)))
    });
    // The Clock alert must wake the device and cover Focus until answered.
    let sleep = session.input(Input::Sleep);
    assert!(target.apply(&mut session, now(), sleep).unwrap());
    while !session.is_asleep() {
        assert!(start.elapsed() < Duration::from_secs(30));
        target.poll(&mut session, now(), start.elapsed()).unwrap();
        thread::sleep(Duration::from_millis(10));
    }
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen,Screen::Clock(view) if view.alert),
    );
    assert!(!session.is_asleep());
    assert_eq!(session.gesture(Gesture::Tap(Zone::Left)), Effect::None);
    target.save_clock(&mut session);
    assert!(session.clock_deadline().unwrap().abs_diff(now() + 300_000) < 2_000);
    wait_for(&mut target, &mut session, |screen| {
        matches!(screen, Screen::Timer(FocusView::Paused(25)))
    });
    assert_eq!(
        session.gesture(Gesture::DoubleTap(Zone::Right)),
        Effect::None
    );
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Apps(view) if view.entries[view.focus as usize].label == "Focus timer"),
    );
    drop(target);
    for file in ["test.bin", "test.bin.apps", "test.bin.lock"] {
        fs::remove_file(directory.join(file)).unwrap();
    }
    fs::remove_dir(directory).unwrap();
}

#[test]
#[ignore = "requires a built ESP image, esp-emu and Python under Linux or WSL"]
fn trmnl_slides_reach_the_shell_from_firmware() {
    use mintley::apps::trmnl::PlayerCommand;
    use mintley::drivers::display::FrameUpdate;
    use mintley::os::permissions::Choice;

    fn demo_slide(frame: &Frame<'_>, top: u8, lower_left: u8) -> bool {
        matches!(&frame.screen, Screen::App(view) if view.title == "TRMNL"
            && view.bitmap.is_some_and(|bitmap| bitmap.size() == (1872, 1404)
                && bitmap.gray(900, 363) == top
                && bitmap.gray(780, 750) == lower_left
                && bitmap.gray(968, 1080) == 8))
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap();
    let mut command = if cfg!(windows) {
        let mut wsl = Command::new("wsl");
        wsl.args(["--exec", "bash"]);
        wsl
    } else {
        Command::new("bash")
    };
    command
        .current_dir(root)
        .args(["firmware/run.sh", "--trmnl-demo", "--timeout", "60s"]);
    let mut target = Target::Esp(Emulator::spawn(&mut command, Vec::new(), Vec::new()).unwrap());
    let mut session = Session::default();
    let started = Instant::now();
    let wait =
        |target: &mut Target, session: &mut Session, label, check: fn(&Frame<'_>) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(25);
            loop {
                assert!(Instant::now() < deadline, "timed out waiting for {label}");
                let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_millis() as u64;
                target.poll(session, now, started.elapsed()).unwrap();
                if session
                    .next_frame(started.elapsed())
                    .is_some_and(|frame| check(&frame))
                {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        };

    wait(&mut target, &mut session, "connected Home", |frame| {
        matches!(&frame.screen, Screen::Home(home) if home.app_count == 4)
            && frame.status.wifi_online()
    });
    assert_eq!(session.input(Input::Move(2)), Effect::None);
    let open = session.input(Input::Select);
    assert_eq!(open, Effect::Trmnl(PlayerCommand::Open));
    target.apply(&mut session, 0, open).unwrap();
    wait(&mut target, &mut session, "local network prompt", |frame| {
        matches!(&frame.screen, Screen::App(view) if view.title == "Permission request"
            && view.message.contains("local network"))
    });
    let answer = session.input(Input::Touch(Zone::Center));
    assert!(matches!(answer, Effect::Answer(_, Choice::WhileOpen)));
    target.apply(&mut session, 0, answer).unwrap();
    wait(&mut target, &mut session, "first slide", |frame| {
        demo_slide(frame, 15, 15)
    });
    let next = session.input(Input::Touch(Zone::Center));
    assert_eq!(next, Effect::Trmnl(PlayerCommand::Next));
    target.apply(&mut session, 0, next).unwrap();
    wait(&mut target, &mut session, "second slide", |frame| {
        demo_slide(frame, 0, 0)
    });

    let settings = session.gesture(Gesture::Tap(Zone::Right));
    assert_eq!(settings, Effect::Trmnl(PlayerCommand::PauseForSettings));
    assert!(session.trmnl_foreground());
    target.apply(&mut session, 0, settings).unwrap();
    wait(&mut target, &mut session, "playlist settings", |frame| {
        matches!(&frame.screen, Screen::Settings(view) if view.title == "TRMNL"
            && view.controls.iter().any(|control| control.label == "Back to playlist")
            && view.entries.iter().any(|entry| entry.label == "Source"))
    });

    let back = session.input(Input::Back);
    assert_eq!(back, Effect::Trmnl(PlayerCommand::Resume));
    target.apply(&mut session, 0, back).unwrap();
    wait(
        &mut target,
        &mut session,
        "retained second slide",
        |frame| frame.update == FrameUpdate::Clean && demo_slide(frame, 0, 0),
    );
    // The retained frame alone cannot prove the firmware player resumed.
    let next = session.gesture(Gesture::Tap(Zone::Center));
    assert_eq!(next, Effect::Trmnl(PlayerCommand::Next));
    target.apply(&mut session, 0, next).unwrap();
    wait(
        &mut target,
        &mut session,
        "third slide after resuming",
        |frame| demo_slide(frame, 0, 15),
    );

    let close = session.gesture(Gesture::Tap(Zone::Left));
    assert_eq!(close, Effect::Trmnl(PlayerCommand::Close));
    assert!(!session.trmnl_foreground());
    target.apply(&mut session, 0, close).unwrap();
    wait(
        &mut target,
        &mut session,
        "Home after closing playlist",
        |frame| {
            frame.update == FrameUpdate::Scene
                && matches!(&frame.screen, Screen::Home(home) if home.entries.iter()
                .any(|entry| entry.action == home.focus && entry.label == "TRMNL"))
        },
    );
}
