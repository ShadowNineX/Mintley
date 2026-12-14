//! Offline integration rig for the real ESP AppStore with platform mocks.
extern crate self as esp_idf_sys;
extern crate self as mintley;
#[path = "../services/temp.rs"]
mod temp;
use std::sync::atomic::{AtomicU8, Ordering};
static NONCE: AtomicU8 = AtomicU8::new(0);

/// Test-only deterministic installation nonce. Never used in firmware.
///
/// # Safety
/// The caller must supply a writable buffer of at least `length` bytes.
pub unsafe fn esp_fill_random(buffer: *mut std::ffi::c_void, length: usize) {
    let next = NONCE.fetch_add(1, Ordering::SeqCst).wrapping_add(1);
    unsafe { std::ptr::write_bytes(buffer, next, length) };
}

pub mod os {
    pub use mintley_core::apps;
    pub use mintley_services::{access, package, slots};

    pub mod filesystem {
        use std::{fs, io, path::Path};
        pub struct Root;
        pub const ROOT: &Root = &Root;
        impl AsRef<std::ffi::OsStr> for Root {
            fn as_ref(&self) -> &std::ffi::OsStr {
                super::storage::disk().as_os_str()
            }
        }
        pub fn ensure(path: &Path, contents: &str) -> io::Result<()> {
            if fs::read(path).is_ok_and(|value| value == contents.as_bytes()) {
                return Ok(());
            }
            fs::write(path, contents)
        }
    }

    pub mod storage {
        use std::{
            error::Error,
            path::{Path, PathBuf},
            sync::OnceLock,
        };
        pub static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
        pub fn disk() -> &'static Path {
            DIRECTORY.get().expect("test disk mounted")
        }
        pub fn mount_data() -> Result<&'static Path, Box<dyn Error>> {
            Ok(disk())
        }
        pub fn crc32(bytes: &[u8]) -> u32 {
            let mut crc = flate2::Crc::new();
            crc.update(bytes);
            crc.sum()
        }
    }

    pub mod app_runtime {
        pub mod access {
            use mintley_services::access::Subject;
            use std::{
                collections::HashSet,
                io,
                sync::{
                    Mutex, OnceLock,
                    atomic::{AtomicBool, Ordering},
                },
            };
            static GRANTS: OnceLock<Mutex<HashSet<[u8; 32]>>> = OnceLock::new();
            pub static FAIL_REMOVE: AtomicBool = AtomicBool::new(false);
            fn grants() -> &'static Mutex<HashSet<[u8; 32]>> {
                GRANTS.get_or_init(|| Mutex::new(HashSet::new()))
            }
            pub fn grant(subject: Subject) {
                grants().lock().unwrap().insert(subject.identity);
            }
            pub fn has_grant(subject: Subject) -> bool {
                grants().lock().unwrap().contains(&subject.identity)
            }
            pub struct GrantStore;
            impl GrantStore {
                pub fn open() -> io::Result<Self> {
                    Ok(Self)
                }
                pub fn stage(&self, _: Subject, _: Subject) -> io::Result<()> {
                    Ok(())
                }
                pub fn remove(&self, subject: Subject) -> io::Result<()> {
                    if FAIL_REMOVE.swap(false, Ordering::SeqCst) {
                        return Err(io::Error::other("injected grant removal failure"));
                    }
                    grants().lock().unwrap().remove(&subject.identity);
                    Ok(())
                }
            }
        }
        pub mod wasm {
            pub fn validate(image: &[u8]) -> Result<(), mintley_core::apps::Failure> {
                if image.starts_with(b"\0asm\x01\0\0\0") {
                    Ok(())
                } else {
                    Err(mintley_core::apps::Failure::Invalid)
                }
            }
        }
        #[allow(dead_code)]
        pub mod store {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../os/esp/app_runtime/store.rs"
            ));
        }
        pub fn sync_launchers(store: &store::AppStore) -> std::io::Result<()> {
            store.sync_launchers()
        }
        pub fn dispatch(
            store: &store::AppStore,
            id: super::apps::UserAppId,
            subject: super::access::Subject,
            action: impl FnOnce() -> std::io::Result<()>,
        ) -> std::io::Result<()> {
            store.with_subject(id, subject, action)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::os::{
        app_runtime::{self, access, store::AppStore},
        apps::{Failure, UserAppId},
        package, slots,
        storage::disk,
    };
    use std::{fs, sync::atomic::Ordering};

    const IMAGE: &[u8] = b"\0asm\x01\0\0\0";
    fn id(text: &str) -> UserAppId {
        UserAppId::parse(text).unwrap()
    }
    fn signed(id: UserAppId, version: u64) -> Vec<u8> {
        package::sign(id, version, 1, 0, IMAGE, &[42; 32]).unwrap()
    }
    fn path(id: &str, file: &str) -> std::path::PathBuf {
        disk().join("apps/packages").join(id).join(file)
    }

    #[test]
    fn quarantine_and_retry_use_the_real_app_store() {
        let directory = crate::temp::TestDir::new();
        super::os::storage::DIRECTORY
            .set(directory.to_path_buf())
            .unwrap();
        fs::create_dir_all(disk().join("usr/bin")).unwrap();
        let store = AppStore::open().unwrap();
        let (healthy, damaged, retry) = (id("healthy"), id("damaged"), id("retry"));
        store.install(healthy, &signed(healthy, 1)).unwrap();
        store.install(damaged, &signed(damaged, 1)).unwrap();
        let queued = store.load_installed(damaged).unwrap().unwrap().subject();
        app_runtime::dispatch(&store, damaged, queued, || Ok(())).unwrap();
        store.install(damaged, &signed(damaged, 2)).unwrap();
        // Even a signed upgrade invalidates the previous instance's actions.
        let stale = app_runtime::dispatch(&store, damaged, queued, || panic!("stale effect"));
        assert_eq!(stale.unwrap_err().kind(), std::io::ErrorKind::InvalidData);
        store.install(retry, &signed(retry, 1)).unwrap();
        let old_damaged = store.load_installed(damaged).unwrap().unwrap().subject();
        let old_retry = store.load_installed(retry).unwrap().unwrap().subject();
        access::grant(old_damaged);
        access::grant(old_retry);

        let newest = path("damaged", "slot-b.bin");
        let backup = path("damaged", "slot-a.bin");
        let mut bytes = fs::read(&newest).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        fs::write(&newest, &bytes).unwrap();
        let backup_bytes = fs::read(&backup).unwrap();
        let launcher = disk().join("usr/bin/damaged");
        let launcher_bytes = fs::read(&launcher).unwrap();
        assert_eq!(store.catalog().unwrap(), vec![healthy, retry]);
        let error = match store.load_installed(damaged) {
            Err(error) => error,
            _ => panic!("damaged app was not quarantined"),
        };
        assert!(slots::is_corrupt(&error));
        assert_eq!(store.load_installed(healthy).unwrap().unwrap().image, IMAGE);
        assert!(matches!(
            store.install(damaged, &signed(damaged, 3)),
            Err(Failure::Storage)
        ));
        app_runtime::sync_launchers(&store).unwrap();
        assert_eq!(fs::read(&newest).unwrap(), bytes);
        assert_eq!(fs::read(&backup).unwrap(), backup_bytes);
        assert_eq!(fs::read(launcher).unwrap(), launcher_bytes);

        // A filesystem error distinct from corruption must fail the catalog,
        // never be silently quarantined as a bad app.
        let io_slot = path("iofault", "slot-a.bin");
        fs::create_dir_all(&io_slot).unwrap();
        let error = store.catalog().unwrap_err();
        assert!(!slots::is_corrupt(&error));
        fs::remove_dir(&io_slot).unwrap();
        fs::remove_dir(io_slot.parent().unwrap()).unwrap();

        // Failure after the durable uninstall marker is not a rollback. A new
        // handle sees the marker, denies install and can retry the operation.
        access::FAIL_REMOVE.store(true, Ordering::SeqCst);
        assert!(store.remove(retry).is_err());
        assert!(path("retry", ".removing").exists());
        assert!(store.load_installed(retry).unwrap().is_none());
        assert!(path("retry", "slot-a.bin").exists());
        assert!(access::has_grant(old_retry));
        drop(store);
        let store = AppStore::open().unwrap();
        assert_eq!(store.catalog().unwrap(), vec![healthy]);
        assert!(matches!(
            store.install(retry, &signed(retry, 1)),
            Err(Failure::Storage)
        ));
        app_runtime::sync_launchers(&store).unwrap();
        assert!(disk().join("usr/bin/retry").exists());
        store.remove(retry).unwrap();
        assert!(!access::has_grant(old_retry));
        assert!(!path("retry", ".removing").exists());
        store.install(retry, &signed(retry, 1)).unwrap();
        let fresh = store.load_installed(retry).unwrap().unwrap().subject();
        assert_ne!(fresh.identity, old_retry.identity);
        assert!(!access::has_grant(fresh));

        // A corrupted signed update cannot expose its older valid signed slot;
        // explicit uninstall works without deleting evidence beforehand.
        assert!(store.load_installed(damaged).is_err());
        store.remove(damaged).unwrap();
        assert!(!newest.exists() && !backup.exists());
        store.install(damaged, &signed(damaged, 1)).unwrap();
        let fresh = store.load_installed(damaged).unwrap().unwrap().subject();
        assert_ne!(fresh.identity, old_damaged.identity);
        assert!(!access::has_grant(fresh));
        assert_eq!(store.catalog().unwrap(), vec![damaged, healthy, retry]);

        // Simulate power loss after uninstall has hidden the app and removed
        // the newer of two committed slots. Reopening must not run the older.
        let crash = id("crash");
        store.install(crash, &signed(crash, 1)).unwrap();
        store.install(crash, &signed(crash, 2)).unwrap();
        let old_crash = store.load_installed(crash).unwrap().unwrap().subject();
        let crash_records = slots::Records {
            slots: [path("crash", "slot-a.bin"), path("crash", "slot-b.bin")],
            max_bytes: package::MAX_PACKAGE_BYTES + 40,
            crc32: super::os::storage::crc32,
        };
        crash_records.begin_removal().unwrap();
        fs::remove_file(&crash_records.slots[1]).unwrap();
        drop(store);
        let store = AppStore::open().unwrap();
        assert!(store.load_installed(crash).unwrap().is_none());
        assert_eq!(store.catalog().unwrap(), vec![damaged, healthy, retry]);
        assert!(matches!(
            store.install(crash, &signed(crash, 1)),
            Err(Failure::Storage)
        ));
        store.remove(crash).unwrap();
        store.install(crash, &signed(crash, 1)).unwrap();
        assert_ne!(
            store.load_installed(crash).unwrap().unwrap().identity,
            old_crash.identity
        );
    }
}
