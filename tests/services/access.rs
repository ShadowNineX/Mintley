use super::*;
use mintley_core::{
    permissions::{Access, Choice, Permission::*, Scope},
    preferences::Format,
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

#[derive(Default)]
struct Memory {
    values: RefCell<BTreeMap<String, Vec<u8>>>,
    fail: Cell<bool>,
}
impl Memory {
    fn read(&self, name: &str, _: Format, out: &mut [u8]) -> io::Result<Option<usize>> {
        Ok(self.values.borrow().get(name).map(|stored| {
            out[..stored.len()].copy_from_slice(stored);
            stored.len()
        }))
    }
    fn write(&self, name: &str, _: Format, bytes: &[u8]) -> io::Result<()> {
        assert!(name.len() <= 15);
        if self.fail.replace(false) {
            return Err(io::ErrorKind::StorageFull.into());
        }
        self.values
            .borrow_mut()
            .insert(name.to_string(), bytes.to_vec());
        Ok(())
    }
    fn remove(&self, name: &str) -> io::Result<()> {
        self.values.borrow_mut().remove(name);
        Ok(())
    }
}

// Keep the same backend across Store reopenings, as flash would.
thread_local! { static FLASH: Memory = Memory::default(); }
struct Flash;
impl Backend for Flash {
    fn open(namespace: &str) -> io::Result<Self> {
        assert_eq!(namespace, "permissions");
        Ok(Self)
    }
    fn read(&self, key: &str, format: Format, out: &mut [u8]) -> io::Result<Option<usize>> {
        FLASH.with(|f| f.read(key, format, out))
    }
    fn write(&self, key: &str, format: Format, bytes: &[u8]) -> io::Result<()> {
        FLASH.with(|f| f.write(key, format, bytes))
    }
    fn remove(&self, key: &str) -> io::Result<()> {
        FLASH.with(|f| f.remove(key))
    }
}

fn app() -> Subject {
    Subject {
        identity: [1; 32],
        version: 1,
        declared: SharedStorage.bit() | Internet.bit(),
        services: 0,
    }
}

#[test]
fn upgrade_is_staged_and_never_grants_new_permissions() {
    let store = Store::<Flash>::open().unwrap();
    let old = app();
    let new = Subject {
        version: 2,
        declared: SharedStorage.bit() | Notifications.bit(),
        ..old
    };
    let mut grants = store.load(old).unwrap();
    assert!(grants.choose(SharedStorage, Scope::Downloads, Choice::Always));
    assert!(grants.choose(Internet, Scope::App, Choice::WhileOpen));
    store.save(old, &grants).unwrap();
    FLASH.with(|f| f.fail.set(true));
    assert!(store.stage(old, new).is_err());
    let reopened = Store::<Flash>::open().unwrap();
    assert_eq!(reopened.load(old).unwrap(), grants);
    assert_eq!(reopened.load(new).unwrap().decision(SharedStorage), None);
    reopened.stage(old, new).unwrap();
    assert_eq!(reopened.load(old).unwrap(), grants);
    let next = reopened.load(new).unwrap();
    assert_eq!(
        next.access(SharedStorage, Scope::Downloads, true),
        Access::Allowed
    );
    assert_eq!(
        next.access(SharedStorage, Scope::Documents, true),
        Access::Ask
    );
    assert_eq!(next.access(Notifications, Scope::App, true), Access::Ask);
    assert_eq!(next.access(Internet, Scope::App, true), Access::Denied);
    assert!(reopened.stage(new, old).is_err());
    reopened.remove(old).unwrap();
    assert_eq!(reopened.load(old).unwrap().decision(Internet), None);
    assert_eq!(reopened.load(new).unwrap(), next);
}

#[test]
fn record_cannot_be_replayed_under_another_installation_or_version() {
    let store = Store::<Flash>::open().unwrap();
    let old = app();
    let reinstall = Subject {
        identity: [2; 32],
        ..old
    };
    let update = Subject { version: 2, ..old };
    assert_ne!(old.identifier(), reinstall.identifier());
    assert_eq!(old.identifier(), update.identifier());
    let mut grants = store.load(old).unwrap();
    assert!(grants.choose(Internet, Scope::App, Choice::Always));
    store.save(old, &grants).unwrap();
    assert!(store.save(reinstall, &grants).is_err());
    assert!(store.stage(old, reinstall).is_err());
    for destination in [reinstall, update] {
        FLASH.with(|f| {
            let bytes = f.values.borrow()[&old.key()].clone();
            f.values.borrow_mut().insert(destination.key(), bytes);
        });
        assert!(store.load(destination).is_err());
    }
}
