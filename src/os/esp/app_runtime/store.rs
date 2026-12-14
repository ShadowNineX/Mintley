use std::{
    error::Error,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use super::access::GrantStore;
use crate::os::storage::{self, crc32};
use mintley::os::access::Subject;
use mintley::os::apps::{Failure, UserAppId};
use mintley::os::{
    filesystem, package,
    slots::{self, Records},
};

const ENVELOPE_MAGIC: &[u8; 8] = b"MINTINS1";
const ENVELOPE_BYTES: usize = 40;
const MAX_APP_BYTES: usize = package::MAX_PACKAGE_BYTES + ENVELOPE_BYTES;
// Serialize package transactions across all AppStore handles.
fn lock_packages() -> io::Result<MutexGuard<'static, ()>> {
    static PACKAGES: Mutex<()> = Mutex::new(());
    PACKAGES
        .lock()
        .map_err(|_| io::Error::other("package lock poisoned"))
}

pub struct Installed {
    pub image: Vec<u8>,
    pub identity: [u8; 32],
    pub permissions: u16,
    pub services: u16,
    pub version: u64,
}

impl Installed {
    pub fn subject(&self) -> Subject {
        Subject {
            identity: self.identity,
            version: self.version,
            declared: self.permissions,
            services: self.services,
        }
    }
}

pub struct AppStore {
    apps: PathBuf,
}

impl AppStore {
    pub fn open() -> Result<Self, Box<dyn Error>> {
        let apps = storage::mount_data()?.join("apps");
        fs::create_dir_all(apps.join("packages"))?;
        Ok(Self { apps })
    }

    pub fn load_installed(&self, id: UserAppId) -> io::Result<Option<Installed>> {
        let _lock = lock_packages()?;
        installed(&self.records(id), id)
    }

    /// Keep a permission edit in the same transaction as the installation
    /// check. Never migrate a grant that was revoked during replacement.
    pub(super) fn with_subject<T>(
        &self,
        id: UserAppId,
        expected: Subject,
        edit: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        let _lock = lock_packages()?;
        let current = installed(&self.records(id), id)?.ok_or(io::ErrorKind::NotFound)?;
        if current.subject() != expected {
            return Err(io::ErrorKind::InvalidData.into());
        }
        drop(current);
        edit()
    }

    pub fn catalog(&self) -> io::Result<Vec<UserAppId>> {
        let _lock = lock_packages()?;
        self.installed_ids()
    }

    fn installed_ids(&self) -> io::Result<Vec<UserAppId>> {
        Ok(self.catalog_state()?.0)
    }

    // Keep corrupt and interrupted-removal launchers intact as evidence, while
    // excluding those apps from the public catalog.
    fn catalog_state(&self) -> io::Result<(Vec<UserAppId>, Vec<UserAppId>)> {
        let mut ids = Vec::new();
        let mut hidden = Vec::new();
        for directory in fs::read_dir(self.apps.join("packages"))? {
            let directory = directory?;
            if !directory.file_type()?.is_dir() {
                continue;
            }
            if let Some(id) = directory.file_name().to_str().and_then(UserAppId::parse) {
                let records = self.records(id);
                if records.removal_pending()? {
                    hidden.push(id);
                    continue;
                }
                match installed(&records, id) {
                    Ok(Some(_)) => ids.push(id),
                    Ok(None) => (),
                    Err(error) if slots::is_corrupt(&error) => hidden.push(id),
                    Err(error) => return Err(error),
                }
            }
        }
        ids.sort_unstable();
        hidden.sort_unstable();
        Ok((ids, hidden))
    }

    /// Restore the public directory after a reset between updating a package
    /// and creating or removing its launcher. Committed slots are authoritative.
    pub(super) fn sync_launchers(&self) -> io::Result<()> {
        let _lock = lock_packages()?;
        let (ids, hidden) = self.catalog_state()?;
        for entry in fs::read_dir(Path::new(filesystem::ROOT).join("usr/bin"))? {
            let entry = entry?;
            if let Some(id) = entry.file_name().to_str().and_then(UserAppId::parse)
                && ids.binary_search(&id).is_err()
                && hidden.binary_search(&id).is_err()
            {
                fs::remove_file(entry.path())?;
            }
        }
        ids.into_iter().try_for_each(create_launcher)
    }

    pub fn install(&self, id: UserAppId, image: &[u8]) -> Result<(), Failure> {
        let parsed = package::parse(image)?;
        if parsed.id.is_some_and(|declared| declared != id) {
            return Err(Failure::Invalid);
        }
        super::wasm::validate(&parsed.image)?;
        let packed = if parsed.kind == package::Kind::Legacy {
            Some(package::pack(&parsed.image)?)
        } else {
            None
        };
        let payload = packed.as_ref().map_or(image, |p| p.as_ref());
        let _lock = lock_packages().map_err(|_| Failure::Storage)?;
        let records = self.records(id);
        if records.removal_pending().map_err(|_| Failure::Storage)? {
            return Err(Failure::Storage);
        }
        let previous_entry = records.latest().map_err(|_| Failure::Storage)?;
        let mut nonce = [0u8; 32];
        let mut preserve = false;
        let mut old_subject = None;
        if let Some((_, old)) = &previous_entry {
            let (old_nonce, old_payload) = unwrap_envelope(old);
            let continuity = package::check_update(id, old_payload, image)?;
            if let Some(old_nonce) = old_nonce {
                let previous = package::parse(old_payload)?;
                let unchanged =
                    previous.kind == parsed.kind && previous.image == parsed.image && !continuity;
                preserve = continuity || unchanged;
                if preserve {
                    nonce.copy_from_slice(old_nonce);
                }
                let subject = identify(id, old_nonce, &previous);
                if continuity {
                    let next = identify(id, &nonce, &parsed);
                    GrantStore::open()
                        .and_then(|store| store.stage(subject, next))
                        .map_err(|_| Failure::Storage)?;
                }
                if !unchanged {
                    old_subject = Some(subject);
                }
            }
        }
        if !preserve {
            unsafe { esp_idf_sys::esp_fill_random(nonce.as_mut_ptr().cast(), nonce.len()) };
        }
        let mut envelope = Vec::with_capacity(ENVELOPE_BYTES + payload.len());
        envelope.extend_from_slice(ENVELOPE_MAGIC);
        envelope.extend_from_slice(&nonce);
        envelope.extend_from_slice(payload);
        let image = envelope.as_slice();
        let previous = previous_entry.map(|(record, _)| record);
        let new_app = previous.is_none();
        let result = create_launcher(id)
            .and_then(|_| records.prepare())
            .and_then(|()| records.commit(previous, image));
        if result.is_err() && new_app {
            let _ = fs::remove_file(launcher(id));
            for slot in &records.slots {
                let _ = fs::remove_file(slot);
            }
            let _ = fs::remove_dir(records.slots[0].parent().unwrap());
        }
        if result.is_ok()
            && let Some(old) = old_subject
        {
            let _ = GrantStore::open().and_then(|store| store.remove(old));
        }
        result.map_err(|error| {
            if error.kind() == io::ErrorKind::StorageFull {
                Failure::StorageFull
            } else {
                Failure::Storage
            }
        })
    }

    pub fn remove(&self, id: UserAppId) -> io::Result<()> {
        let _lock = lock_packages()?;
        let records = self.records(id);
        let subject = match records.latest_for_removal() {
            Ok(Some((_, data))) => match installed_data(&data, id) {
                Ok(app) => Some(app.subject()),
                Err(error) if slots::is_corrupt(&error) => None,
                Err(error) => return Err(error),
            },
            Ok(None) => None,
            Err(error) if slots::is_corrupt(&error) => None,
            Err(error) => return Err(error),
        };
        // The marker is durable before grant or slot changes. If power fails,
        // neither the current nor the backup slot can be launched as a rollback.
        records.begin_removal()?;
        if let Some(app) = subject {
            GrantStore::open()?.remove(app)?;
        }
        for slot in &records.slots {
            match fs::remove_file(slot) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        match fs::remove_file(launcher(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        records.finish_removal()?;
        let _ = fs::remove_dir(records.slots[0].parent().unwrap());
        Ok(())
    }

    fn records(&self, id: UserAppId) -> Records {
        let dir = self.apps.join("packages").join(id.as_str());
        let slots = ["slot-a.bin", "slot-b.bin"].map(|slot| dir.join(slot));
        Records {
            slots,
            max_bytes: MAX_APP_BYTES,
            crc32,
        }
    }
}

fn installed(records: &Records, id: UserAppId) -> io::Result<Option<Installed>> {
    let Some((_, data)) = records.latest()? else {
        return Ok(None);
    };
    installed_data(&data, id).map(Some)
}

fn installed_data(data: &[u8], id: UserAppId) -> io::Result<Installed> {
    let (nonce, payload) = unwrap_envelope(data);
    let parsed = package::parse(payload).map_err(|failure| match failure {
        Failure::Invalid => slots::corrupt("invalid stored package"),
        _ => io::Error::other("could not read stored package"),
    })?;
    if parsed.id.is_some_and(|declared| declared != id) {
        return Err(slots::corrupt("stored package ID mismatch"));
    }
    let subject = identify(id, nonce.unwrap_or(&[0; 32]), &parsed);
    Ok(Installed {
        image: parsed.image,
        identity: subject.identity,
        permissions: subject.declared,
        services: subject.services,
        version: subject.version,
    })
}

fn identify(id: UserAppId, nonce: &[u8; 32], parsed: &package::Parsed) -> Subject {
    let signer = match &parsed.kind {
        package::Kind::Signed(key) | package::Kind::Development(key) => Some(key),
        package::Kind::Legacy => None,
    };
    Subject {
        identity: package::identity(id, nonce, signer),
        version: parsed.version,
        declared: parsed.permissions,
        services: parsed.services,
    }
}

fn unwrap_envelope(data: &[u8]) -> (Option<&[u8; 32]>, &[u8]) {
    if data.starts_with(ENVELOPE_MAGIC) && data.len() > ENVELOPE_BYTES {
        (
            Some(data[8..ENVELOPE_BYTES].try_into().unwrap()),
            &data[ENVELOPE_BYTES..],
        )
    } else {
        (None, data)
    }
}

pub(crate) fn launcher(id: UserAppId) -> PathBuf {
    Path::new(filesystem::ROOT)
        .join("usr/bin")
        .join(id.as_str())
}

fn create_launcher(id: UserAppId) -> io::Result<()> {
    filesystem::ensure(&launcher(id), &format!("/bin/apps run {}\n", id.as_str()))
}
