//! Run the signed logger behind the real Clock screen, using the normal
//! simulator transport for installation, input, consent and service status.

use super::*;
use mintley::api::Permission;
use mintley::os::{apps::UserAppId, package, permissions::Choice};
use std::time::{SystemTime, UNIX_EPOCH};

struct Rig {
    target: Target,
    session: Session,
    started: Instant,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

impl Rig {
    fn start() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let image = fs::read(
            root.join("target/wasm32-unknown-unknown/release/examples/sensor_logger.wasm"),
        )
        .expect("build the Wasm SDK examples first");
        let id = UserAppId::parse("sensor-log").unwrap();
        let permissions = Permission::SharedStorage.bit()
            | Permission::Bluetooth.bit()
            | Permission::BackgroundExecution.bit();
        let mut seed = [0; 32];
        for chunk in seed.as_chunks_mut::<16>().0 {
            *chunk = crate::enrollment::random().unwrap();
        }
        let signed = package::sign(id, 1, permissions, 1, &image, &seed).unwrap();
        let mut command = if cfg!(windows) {
            let mut wsl = Command::new("wsl");
            wsl.args(["--exec", "env"]);
            wsl
        } else {
            Command::new("env")
        };
        command.current_dir(root).args([
            "PYTHONPATH=target/esp-tools/bumble-test",
            "python3",
            "-B",
            "tests/firmware/sensor.py",
            "--clock-peer",
        ]);
        Self {
            target: Target::Esp(Emulator::spawn(&mut command, vec![(id, signed)], vec![]).unwrap()),
            session: Session::default(),
            started: Instant::now(),
        }
    }

    fn send(&mut self, input: Input) {
        self.send_checked(input, |_| true);
    }

    #[track_caller]
    fn send_checked(&mut self, input: Input, expected: fn(&Effect) -> bool) {
        let effect = self.session.input(input);
        assert!(expected(&effect));
        assert!(self.target.apply(&mut self.session, now(), effect).unwrap());
    }

    #[track_caller]
    fn wait(&mut self, label: &str, mut ready: impl FnMut(&Screen<'_>) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let elapsed = self.started.elapsed();
            assert!(Instant::now() < deadline, "timed out waiting for {label}");
            self.target.poll(&mut self.session, now(), elapsed).unwrap();
            self.target.save_clock(&mut self.session);
            if let Some(frame) = self.session.next_frame(elapsed)
                && ready(&frame.screen)
            {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn select_app(&mut self, name: &str) {
        let mut movement = 0;
        self.wait(name, |screen| {
            let Screen::Apps(view) = screen else {
                return false;
            };
            if !view.can_open {
                return false;
            }
            let tile = view.entries.iter().find(|tile| tile.label == name).unwrap();
            movement = tile.action - view.focus;
            true
        });
        if movement != 0 {
            self.send(Input::Move(movement));
        }
        self.send(Input::Select);
    }
}

#[test]
#[ignore = "requires ESP emulator, Bumble and the Wasm SDK examples"]
fn sensor_behind_native_clock() {
    let mut rig = Rig::start();
    rig.wait(
        "signed installation",
        |screen| matches!(screen, Screen::Home(v) if v.app_count == 5),
    );

    // The guest cannot administer the radio. Connect from system Settings.
    for input in [
        Input::Connectivity,
        Input::Move(1),
        Input::Select,
        Input::Select,
    ] {
        rig.send(input);
    }
    rig.wait("connectable sensor", |screen| matches!(screen, Screen::Settings(v)
        if v.entries.iter().any(|row| row.label == "Mintley Test Sensor" && row.enabled && v.focus == row.action)));
    rig.send(Input::Select);
    rig.wait(
        "sensor link",
        |screen| matches!(screen, Screen::Settings(v) if v.status.starts_with("Connected")),
    );
    rig.send(Input::Back);
    rig.send(Input::Back);
    assert_eq!(
        rig.session.gesture(Gesture::Hold(Zone::Center)),
        Effect::None
    );
    rig.select_app("Sensor log");

    for name in ["Documents", "Bluetooth device", "run in the background"] {
        rig.wait(name, |screen| matches!(screen, Screen::App(v) if v.title == "Permission request" && v.message.contains(name)));
        rig.send_checked(Input::Touch(Zone::Right), |e| {
            matches!(e, Effect::Answer(_, Choice::Always))
        });
    }
    rig.wait(
        "initial empty log",
        |screen| matches!(screen, Screen::App(v) if v.message == "Waiting for sample"),
    );
    rig.send(Input::Back);
    rig.select_app("Clock");
    rig.wait("Clock", |screen| matches!(screen, Screen::Clock(_)));
    for input in [Input::Move(-1), Input::Select, Input::Select] {
        rig.send(input);
    }
    // The first sample is due after four seconds. The stopwatch must keep
    // receiving ticks and the logger must never take over the screen.
    let mut readings = std::collections::BTreeSet::new();
    let start = Instant::now();
    rig.wait("stopwatch ticks across the scheduled job", |screen| {
        let Screen::Clock(clock) = screen else {
            panic!("logger displaced Clock")
        };
        assert_eq!(clock.title, "Running");
        readings.insert(clock.digits.clone());
        start.elapsed() >= Duration::from_secs(9) && readings.len() >= 8
    });
    for input in [Input::Select, Input::Back, Input::Back] {
        rig.send(input);
    }
    rig.select_app("Sensor log");
    rig.wait("saved sensor value", |screen| {
        matches!(screen, Screen::App(v)
        if v.title == "Sensor log" && v.message == "Mintley Test Sensor")
    });

    // Exercise Stop through the Settings screen, including fresh input
    // after each change of selection.
    rig.send(Input::Connectivity);
    for _ in 0..5 {
        rig.send(Input::Move(1));
    }
    rig.send(Input::Select);
    rig.wait(
        "app permissions",
        |screen| matches!(screen, Screen::Settings(v) if v.title == "Apps"),
    );
    rig.send(Input::Move(-1));
    rig.wait("logger selected", |screen| {
        matches!(screen, Screen::Settings(v)
        if v.entries.iter().any(|row| row.action == v.focus && row.label == "sensor-log"))
    });
    rig.send_checked(Input::Select, |e| matches!(e, Effect::InspectAccess(_)));
    rig.wait(
        "running service",
        |screen| matches!(screen, Screen::Settings(v) if v.entries.len() == 4),
    );
    rig.send(Input::Move(-1));
    rig.wait("stop selected", |screen| {
        matches!(screen, Screen::Settings(v)
        if v.entries.iter().any(|row| row.action == v.focus && row.label == "Stop service"))
    });
    rig.send_checked(Input::Select, |e| matches!(e, Effect::StopService(_)));
    rig.wait("service stopped", |screen| {
        matches!(screen, Screen::Settings(v)
        if v.entries.len() == 3 && v.entries.iter().all(|row| row.detail == "Always allow"))
    });
}
