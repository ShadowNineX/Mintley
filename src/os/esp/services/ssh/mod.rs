mod keys;
mod transport;

use super::shell;
use crate::os::app_runtime::store as app_store;

pub fn active() -> bool {
    transport::active()
}

pub fn handle(line: &str, asleep: bool) -> bool {
    match line {
        "ssh-stop" => transport::stop(),
        "ssh-start" => start(asleep),
        "app-local-http" => shell::enable_local_http(),
        line if line.starts_with("ssh-enable ") && !asleep => {
            if save_key(&line["ssh-enable ".len()..]) {
                start(false);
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

fn start(asleep: bool) {
    if asleep {
        println!("MINTLEY SSH ERROR asleep");
    } else if app_store::mount_data().is_err() || transport::start(22).is_err() {
        println!("MINTLEY SSH ERROR start");
    }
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
