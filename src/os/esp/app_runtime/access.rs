//! Privileged service boundary shared by interactive apps and background jobs.
use crate::reports;
use mintley::{
    api::{
        Permission,
        request::{MAX_PAYLOAD_BYTES, Request, Status},
    },
    os::{
        access::{Store, Subject},
        app_ui::Toast,
        permissions::{Access, Grants, Scope},
        shared,
    },
};
use std::io;

pub(crate) type GrantStore = Store<crate::drivers::nvs::Nvs>;

pub(crate) const TRMNL: Subject = Subject {
    identity: *b"mintley:system:trmnl:permissions",
    version: 1,
    declared: Permission::Internet.bit()
        | Permission::LocalNetwork.bit()
        | Permission::DeviceInformation.bit()
        | Permission::BackgroundExecution.bit(),
    services: 1,
};

pub(crate) fn trmnl_grants() -> io::Result<Grants> {
    GrantStore::open()?.load(TRMNL)
}

pub(crate) fn save_trmnl(grants: &Grants) -> io::Result<()> {
    GrantStore::open()?.save(TRMNL, grants)
}

pub(super) fn scope(request: &Request) -> Result<Scope, Status> {
    use Permission::*;
    let data = request.payload();
    Ok(match request.operation {
        DeviceInformation => match data {
            b"id" => Scope::AppId,
            b"battery" => Scope::Battery,
            _ => return Err(Status::Invalid),
        },
        Bluetooth if data.len() == 8 && data[6..] != [0, 0] => {
            Scope::Peer(data[..6].try_into().unwrap())
        }
        Bluetooth => return Err(Status::Invalid),
        SharedStorage if data.starts_with(b"documents\n") => Scope::Documents,
        SharedStorage if data.starts_with(b"downloads\n") => Scope::Downloads,
        SharedStorage => return Err(Status::Invalid),
        Notifications => {
            std::str::from_utf8(data)
                .ok()
                .and_then(Toast::new)
                .ok_or(Status::Invalid)?;
            Scope::App
        }
        Internet | LocalNetwork => {
            std::str::from_utf8(data).map_err(|_| Status::Invalid)?;
            Scope::App
        }
        BackgroundExecution | PreventSleep => Scope::App,
    })
}

pub(super) fn execute(
    subject: Subject,
    request: &Request,
    foreground: bool,
) -> Result<Vec<u8>, Status> {
    execute_checked(subject, request, foreground, || true)
}

pub(super) fn execute_checked(
    subject: Subject,
    request: &Request,
    foreground: bool,
    current: impl Fn() -> bool,
) -> Result<Vec<u8>, Status> {
    use Permission::*;
    let scope = scope(request)?;
    let authorize = || {
        let grants = GrantStore::open()
            .and_then(|store| store.load(subject))
            .map_err(|_| Status::Failed)?;
        if !current() {
            return Err(Status::Cancelled);
        }
        if grants.access(request.operation, scope, foreground) != Access::Allowed {
            return Err(Status::Denied);
        }
        Ok(())
    };
    let payload = request.payload();
    if !matches!(request.operation, Internet | LocalNetwork) {
        authorize()?;
    }
    match request.operation {
        Internet | LocalNetwork => crate::os::network::app_fetch(
            std::str::from_utf8(payload).map_err(|_| Status::Invalid)?,
            request.operation == LocalNetwork,
            MAX_PAYLOAD_BYTES,
            authorize,
        ),
        Notifications => {
            let toast = std::str::from_utf8(payload)
                .ok()
                .and_then(Toast::new)
                .ok_or(Status::Invalid)?;
            notify(subject, toast)?;
            Ok(Vec::new())
        }
        SharedStorage => {
            let root = crate::os::storage::mount_data()
                .map_err(|_| Status::Failed)?
                .join("shared");
            match std::fs::create_dir(&root) {
                Ok(()) => (),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(Status::Failed),
            }
            let folder = if scope == Scope::Downloads {
                "downloads"
            } else {
                "documents"
            };
            shared::execute(&root, folder, &payload[folder.len() + 1..])
        }
        Bluetooth => {
            let Scope::Peer(peer) = scope else {
                return Err(Status::Invalid);
            };
            crate::os::services::sensor::read(peer, u16::from_le_bytes([payload[6], payload[7]]))
        }
        DeviceInformation if scope == Scope::AppId => Ok(subject.identifier().to_vec()),
        DeviceInformation => crate::drivers::battery::reading()
            .percent
            .map(|level| vec![level])
            .ok_or(Status::Failed),
        BackgroundExecution | PreventSleep => Err(Status::Unsupported),
    }
}

fn notify(subject: Subject, toast: Toast) -> Result<(), Status> {
    use std::{
        sync::Mutex,
        time::{Duration, Instant},
    };
    static RECENT: Mutex<Vec<([u8; 32], Instant)>> = Mutex::new(Vec::new());
    let mut recent = RECENT.lock().map_err(|_| Status::Failed)?;
    recent.retain(|(_, at)| at.elapsed() < Duration::from_secs(3));
    if recent.len() >= 8 || recent.iter().any(|(app, _)| *app == subject.identity) {
        return Err(Status::Capacity);
    }
    recent.push((subject.identity, Instant::now()));
    reports::toast(toast);
    Ok(())
}
