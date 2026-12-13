mod keys;
mod packages;
mod terminal;
mod transport;

use std::{
    ffi::{CStr, c_int},
    fs::File,
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use mintley::os::apps::{AppId, Failure, MAX_MODULE_BYTES, UserAppId};

use super::shell::Session;
use crate::os::app_runtime::{
    self as app_host,
    store::{self as app_store, AppStore},
};

const USAGE: &str = "Usage: apps list | install ID FILE | install-url ID URL | run ID | remove ID";

static APPS_CHANGED: AtomicBool = AtomicBool::new(false);

pub fn take_apps_changed() -> bool {
    APPS_CHANGED.swap(false, Ordering::AcqRel)
}

#[cfg(feature = "trmnl-x")]
pub fn active() -> bool {
    transport::active()
}

pub fn handle(line: &str, asleep: bool) -> bool {
    match line {
        "ssh-stop" => transport::stop(),
        "ssh-start" => start(asleep),
        "app-local-http" => packages::enable_local_http(),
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

fn apps(session: &Session, args: &[&CStr], output: &mut dyn Write) -> c_int {
    let result = manage(session, args);
    let (message, code) = match result {
        Ok(Some(message)) => (message, 0),
        Ok(None) => (USAGE.into(), 2),
        Err(error) => (error.message().into(), 1),
    };
    if writeln!(output, "{message}").is_ok() {
        code
    } else {
        1
    }
}

fn manage(session: &Session, args: &[&CStr]) -> Result<Option<String>, Failure> {
    let store = AppStore::open().map_err(|_| Failure::Storage)?;
    let message = match args {
        [command] if *command == c"list" => {
            let mut list = AppId::SYSTEM
                .map(|app| format!("{} [system] {}", app.id(), app.title()))
                .join("\n");
            for id in store.catalog().map_err(|_| Failure::Storage)? {
                list.push('\n');
                list.push_str(id.as_str());
            }
            list
        }
        [command, id, path] if *command == c"install" => {
            let id = parse_user_id(id)?;
            let path = session.resolve(path).ok_or(Failure::Storage)?;
            let mut image = Vec::new();
            image
                .try_reserve_exact(MAX_MODULE_BYTES + 1)
                .map_err(|_| Failure::Memory)?;
            File::open(path)
                .map_err(|_| Failure::Storage)?
                .take((MAX_MODULE_BYTES + 1) as u64)
                .read_to_end(&mut image)
                .map_err(|_| Failure::Storage)?;
            install(&store, id, &image)?
        }
        [command, id, url] if *command == c"install-url" => {
            let id = parse_user_id(id)?;
            let url = url.to_str().map_err(|_| Failure::Download)?;
            let image = packages::download(url)?;
            install(&store, id, &image)?
        }
        [command, id] if *command == c"run" => {
            let id = parse_user_id(id)?;
            let image = store
                .load(id)
                .map_err(|_| Failure::Storage)?
                .ok_or(Failure::Unavailable)?;
            format!("App returned {}", app_host::run_background(&image)?)
        }
        [command, id] if *command == c"remove" => {
            let id = match AppId::parse(id.to_str().map_err(|_| Failure::Invalid)?)
                .ok_or(Failure::Invalid)?
            {
                AppId::User(id) => id,
                _ => return Err(Failure::Protected),
            };
            store.remove(id).map_err(|_| Failure::Storage)?;
            APPS_CHANGED.store(true, Ordering::Release);
            format!("Removed {}", id.as_str())
        }
        _ => return Ok(None),
    };
    Ok(Some(message))
}

fn install(store: &AppStore, id: UserAppId, image: &[u8]) -> Result<String, Failure> {
    store.install(id, image)?;
    APPS_CHANGED.store(true, Ordering::Release);
    Ok(format!("Installed {}", id.as_str()))
}

fn parse_user_id(id: &CStr) -> Result<UserAppId, Failure> {
    UserAppId::parse(id.to_str().map_err(|_| Failure::Invalid)?).ok_or(Failure::Invalid)
}
