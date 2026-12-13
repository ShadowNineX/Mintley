//! Opt-in end-to-end test. No window, account provisioning, or personal flash.

use std::{
    fs,
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use mintley_core::{
    navigation::NavigationInput as Input,
    touch::{Gesture, Zone},
};
use mintley_session::Session;
use mintley_ui::Screen;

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
    let wait_for = |target: &mut Target, session: &mut Session, ready: fn(&Screen<'_>) -> bool| {
        loop {
            let elapsed = start.elapsed();
            assert!(
                elapsed < Duration::from_secs(40),
                "timed out waiting for the firmware view"
            );
            target.poll(session, 0, elapsed).unwrap();
            if let Some(frame) = session.next_frame(elapsed)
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
    for input in [
        Input::Move(-1),
        Input::Select,
        Input::Vertical(1),
        Input::Select,
    ] {
        let effect = session.input(input);
        assert!(target.apply(&mut session, 0, effect).unwrap());
    }
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::App(view) if view.message == "Local time" && view.title.len() == 5 && view.title.contains(':')),
    );
    for gesture in [Gesture::Tap(Zone::Left), Gesture::Hold(Zone::Right)] {
        let effect = session.gesture(gesture);
        assert!(target.apply(&mut session, 0, effect).unwrap());
    }
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::App(view) if view.title == "Remove Clock?"),
    );
    let cancel = session.input(Input::Back);
    assert!(target.apply(&mut session, 0, cancel).unwrap());
    wait_for(
        &mut target,
        &mut session,
        |screen| matches!(screen, Screen::Apps(view) if view.entries[view.focus as usize].label == "Clock"),
    );
    drop(target);
    for file in ["test.bin", "test.bin.apps", "test.bin.lock"] {
        fs::remove_file(directory.join(file)).unwrap();
    }
    fs::remove_dir(directory).unwrap();
}
