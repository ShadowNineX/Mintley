use std::{
    ffi::{CStr, c_int},
    fs::File,
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use mintley::os::apps::{AppId, Failure, MAX_MODULE_BYTES, UserAppId};

use super::Session;
use crate::os::app_runtime::{self as app_host, store::AppStore};
#[cfg(not(feature = "trmnl-x"))]
use crate::os::packages::download;

#[cfg(feature = "trmnl-x")]
fn download(url: &str) -> Result<Vec<u8>, Failure> {
    crate::os::network::download(url.into(), MAX_MODULE_BYTES, |_| false)
        .map_err(|_| Failure::Download)
}

pub(super) const HANDLER: super::Handler = super::Handler::Rust(run);
pub(super) const USAGE: &str =
    "apps list | install ID FILE | install-url ID URL | run ID | remove ID";

static APPS_CHANGED: AtomicBool = AtomicBool::new(false);

pub(in crate::os) fn take_apps_changed() -> bool {
    APPS_CHANGED.swap(false, Ordering::AcqRel)
}

fn run(session: &Session, args: &[&CStr], output: &mut dyn Write) -> c_int {
    if matches!(args, [cmd, _, _] if *cmd == c"install-url") && !crate::os::network::online() {
        let _ = writeln!(
            output,
            "Connect to Wi-Fi before downloading apps. Use wifi scan or Settings."
        );
        return 1;
    }
    let result = manage(session, args);
    let (message, code) = match result {
        Ok(Some(message)) => (message, 0),
        Ok(None) => (format!("Usage: {USAGE}"), 2),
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
            let image = download(url)?;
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

// Only launch installed packages. A file in /home never becomes a command.
pub(super) fn launch(
    session: &Session,
    raw: &[u8],
    argc: usize,
    output: &mut dyn Write,
) -> Option<c_int> {
    let name = raw.strip_prefix(b"/usr/bin/").unwrap_or(raw);
    let id = UserAppId::parse(std::str::from_utf8(name).ok()?)?;
    if !app_host::store::launcher(id).is_file() {
        return None;
    }
    if argc != 1 {
        return Some(2);
    }
    let id = std::ffi::CString::new(name).ok()?;
    Some(run(session, &[c"run", &id], output))
}
