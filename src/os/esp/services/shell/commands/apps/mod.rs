use std::{
    ffi::{CStr, c_int},
    fs::File,
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

use mintley::os::apps::{AppId, Failure, UserAppId};
use mintley::os::package::MAX_PACKAGE_BYTES;

use super::Session;
use crate::os::app_runtime::{self as app_host, store::AppStore};
#[cfg(not(feature = "trmnl-x"))]
use crate::os::packages::download;

#[cfg(feature = "trmnl-x")]
fn download(url: &str) -> Result<Vec<u8>, Failure> {
    crate::os::network::download(url.into(), MAX_PACKAGE_BYTES, |_| false)
        .map_err(|_| Failure::Download)
}

pub(super) const HANDLER: super::Handler = super::Handler::Rust(run);
pub(super) const USAGE: &str = "apps list | install ID FILE | install-url ID URL | begin ID SIZE | data HEX | commit | cancel | run ID | remove ID";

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
    // Keep uploaded bytes in this terminal only. An unfinished transfer is
    // dropped with the session, including on idle timeout or disconnect.
    if matches!(args.first(), Some(cmd) if matches!(cmd.to_bytes(), b"begin" | b"data" | b"commit" | b"cancel"))
    {
        return transfer(session, args).map(Some);
    }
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
                .try_reserve_exact(MAX_PACKAGE_BYTES + 1)
                .map_err(|_| Failure::Memory)?;
            File::open(path)
                .map_err(|_| Failure::Storage)?
                .take((MAX_PACKAGE_BYTES + 1) as u64)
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
            format!("App returned {}", app_host::run_background(&store, id)?)
        }
        [command, id] if *command == c"remove" => {
            let id = match AppId::parse(id.to_str().map_err(|_| Failure::Invalid)?)
                .ok_or(Failure::Invalid)?
            {
                AppId::User(id) => id,
                _ => return Err(Failure::Protected),
            };
            // A partially completed removal can already hide both slots.
            let result = store.remove(id);
            APPS_CHANGED.store(true, Ordering::Release);
            result.map_err(|_| Failure::Storage)?;
            format!("Removed {}", id.as_str())
        }
        _ => return Ok(None),
    };
    Ok(Some(message))
}

fn transfer(session: &Session, args: &[&CStr]) -> Result<String, Failure> {
    let mut upload = session.upload.borrow_mut();
    match args {
        [cmd, id, size] if *cmd == c"begin" && session.interactive => {
            upload.cancel();
            let size = size
                .to_str()
                .ok()
                .and_then(|s| s.parse().ok())
                .ok_or(Failure::Transfer)?;
            upload.begin(parse_user_id(id)?, size)?;
            Ok("Received 0".into())
        }
        [cmd, data] if *cmd == c"data" => {
            let received = upload.receive(data.to_str().unwrap_or_default())?;
            Ok(format!("Received {received}"))
        }
        [cmd] if *cmd == c"commit" => {
            let (id, image) = upload.finish()?;
            let store = AppStore::open().map_err(|_| Failure::Storage)?;
            install(&store, id, &image)
        }
        [cmd] if *cmd == c"cancel" => {
            upload.cancel();
            Ok("Upload cancelled".into())
        }
        _ => {
            upload.cancel();
            Err(Failure::Transfer)
        }
    }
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
    // Older installs may leave a Clock launcher on disk. Keep that file and
    // package intact, but never dispatch it as a guest executable.
    let legacy_clock = raw.eq_ignore_ascii_case(b"clock")
        || std::ffi::CString::new(raw)
            .ok()
            .and_then(|path| session.resolve(&path))
            .is_some_and(|path| {
                path.to_str().is_some_and(|path| {
                    std::path::Path::new(mintley::os::filesystem::ROOT)
                        .join("usr/bin/clock")
                        .to_str()
                        .is_some_and(|clock| path.eq_ignore_ascii_case(clock))
                })
            });
    if legacy_clock {
        let _ = writeln!(output, "Clock is a system app; open it from the launcher.");
        return Some(1);
    }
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
