mod keys;
pub(crate) mod password;
mod transport;

use super::storage;
use crate::reports::{self, Event};
use mintley::os::ssh::State;
use std::sync::Mutex;

struct Control {
    state: State,
    desired: bool,
}
static CONTROL: Mutex<Control> = Mutex::new(Control {
    state: State::Off,
    desired: false,
});

fn transition(control: &mut Control, state: State) {
    if control.state != state {
        control.state = state;
        reports::publish(Event::SshState(state));
    }
}

/// The listener and worker are absent by default, including after a reboot.
pub fn state() -> State {
    CONTROL
        .lock()
        .map_or(State::Failed, |control| control.state)
}

pub fn active() -> bool {
    transport::active()
}

pub fn cancel_setup() {
    if password::pending() {
        password::clear_setup();
        set_enabled(false, false);
    }
}

/// Settings and trusted console launches share the same ephemeral switch.
pub fn set_enabled(enabled: bool, asleep: bool) {
    let Ok(mut control) = CONTROL.lock() else {
        return;
    };
    control.desired = enabled;
    if !enabled {
        transport::stop();
        if transport::active() {
            transition(&mut control, State::Stopping);
        } else {
            transition(&mut control, State::Off);
        }
        return;
    }
    if transport::active() && control.state != State::Stopping {
        return;
    }
    if asleep {
        control.desired = false;
        if !transport::active() {
            transition(&mut control, State::Failed);
        }
        println!("MINTLEY SSH ERROR asleep");
        return;
    }
    if transport::active() {
        // If a stop is in progress, finished() starts a fresh worker after it
        // has fully released the previous listener and session.
        return;
    }
    start_locked(&mut control);
}

fn start_locked(control: &mut Control) {
    transition(control, State::Starting);
    if storage::mount_data().is_err() || transport::start(22).is_err() {
        control.desired = false;
        transition(control, State::Failed);
        println!("MINTLEY SSH ERROR start");
    }
}

// Called by the worker after binding the listener, before reporting READY.
fn ready() {
    if let Ok(mut control) = CONTROL.lock() {
        if control.desired && control.state == State::Starting {
            transition(&mut control, State::On);
        }
    }
}

// Called only after the worker has dropped its listener and session.
fn finished(error: Option<&'static str>, active: transport::ActiveServer) {
    if let Ok(mut control) = CONTROL.lock() {
        drop(active);
        if control.state == State::Stopping {
            transition(&mut control, State::Off);
            if control.desired {
                start_locked(&mut control);
            }
        } else if let Some(reason) = error {
            control.desired = false;
            transition(
                &mut control,
                if matches!(reason, "missing-key" | "invalid-key") {
                    State::NeedsKey
                } else {
                    State::Failed
                },
            );
        } else {
            control.desired = false;
            transition(&mut control, State::Off);
        }
    }
}

pub fn handle(line: &str, asleep: bool) -> bool {
    match line {
        "ssh-stop" => set_enabled(false, asleep),
        "ssh-start" => set_enabled(true, asleep),
        "ssh-state" => reports::publish(Event::SshState(state())),
        line if line.starts_with("ssh-enable ") && !asleep => {
            if save_key(&line["ssh-enable ".len()..]) {
                set_enabled(true, false);
            }
        }
        line if line.starts_with("ssh-enable ") => println!("MINTLEY SSH ERROR asleep"),
        line if line.starts_with("ssh-key ") => {
            save_key(&line["ssh-key ".len()..]);
        }
        _ => return false,
    }
    true
}

fn save_key(key_line: &str) -> bool {
    if keys::provision(key_line).is_ok() {
        println!("MINTLEY SSH KEY SAVED");
        true
    } else {
        println!("MINTLEY SSH ERROR key");
        false
    }
}
