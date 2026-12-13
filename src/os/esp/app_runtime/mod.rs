use mintley::os::apps::{
    AppId, Command, Failure, LOAD_CHUNK_BYTES, MAX_MODULE_BYTES, Report, UserAppId,
};

pub(super) mod store;
mod wasm;

use self::store::AppStore;
use crate::os::Preferences;
use mintley::os::app_ui;

pub(super) fn run_background(image: &[u8]) -> Result<i32, Failure> {
    let output = wasm::run(image, false)?;
    if let Some(toast) = &output.toast {
        crate::report!("{}", app_ui::Report::Toast(toast));
    }
    Ok(output.value)
}

#[cfg(not(feature = "trmnl-x"))]
const MAX_LINE_BYTES: usize = 200;

pub struct BundledApp<'a> {
    pub id: &'a str,
    pub wasm: &'a [u8],
}

struct Transfer {
    id: UserAppId,
    expected: usize,
    image: Vec<u8>,
}

pub struct AppHost {
    store: Option<AppStore>,
    #[cfg(not(feature = "trmnl-x"))]
    line: [u8; MAX_LINE_BYTES],
    #[cfg(not(feature = "trmnl-x"))]
    length: Option<usize>,
    transfer: Option<Transfer>,
    foreground: Option<UserAppId>,
    minute: Option<u16>,
}

impl AppHost {
    pub fn open(bundled_apps: &[BundledApp<'_>]) -> Self {
        let store = AppStore::open()
            .inspect_err(|error| eprintln!("App storage: {error}"))
            .ok();
        if let Some(store) = &store
            && let Err(error) = store.sync_launchers()
        {
            eprintln!("App launchers: {error}");
        }
        let host = Self {
            store,
            #[cfg(not(feature = "trmnl-x"))]
            line: [0; MAX_LINE_BYTES],
            #[cfg(not(feature = "trmnl-x"))]
            length: None,
            transfer: None,
            foreground: None,
            minute: None,
        };
        if !bundled_apps.is_empty()
            && let Err(error) = host.provision_bundled_apps(bundled_apps)
        {
            eprintln!("Default apps: {}", error.message());
        }
        host
    }

    fn provision_bundled_apps(&self, packages: &[BundledApp<'_>]) -> Result<(), Failure> {
        let prefs = Preferences::open("mintley").map_err(|_| Failure::Storage)?;
        let key = "bundled_apps";
        if prefs
            .key(key)
            .get::<u8>()
            .map_err(|_| Failure::Storage)?
            .is_some()
        {
            return Ok(());
        }
        let store = self.store()?;
        for package in packages {
            let id = UserAppId::parse(package.id).ok_or(Failure::Invalid)?;
            if self.image(id)?.is_none() {
                store.install(id, package.wasm)?;
            }
        }
        prefs
            .key(key)
            .set(1u8)
            .map(|_| ())
            .map_err(|_| Failure::Storage)
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub fn report_status(&self) {
        publish(self.catalog());
    }

    pub fn tick(&mut self, minute: u16) {
        if self.minute == Some(minute) {
            return;
        }
        self.minute = Some(minute);
        wasm::set_minute(minute);
        if let Some(id) = self.foreground
            && self.transfer.is_none()
        {
            publish(self.run_foreground(id));
        }
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub fn handle(
        &mut self,
        byte: u8,
        asleep: bool,
        handle_service: impl FnOnce(&str, bool) -> bool,
    ) -> bool {
        if byte == b'~' {
            self.length = Some(0);
            return true;
        }
        let Some(length) = self.length else {
            return false;
        };
        match byte {
            b'\r' => (),
            b'\n' => {
                self.length = None;
                let line = self.line;
                let line = line
                    .get(..length)
                    .and_then(|bytes| std::str::from_utf8(bytes).ok());
                if line.is_some_and(|line| handle_service(line, asleep)) {
                    return true;
                }
                if let Some(command) = line.and_then(mintley::os::apps::decode_command) {
                    self.dispatch(command, asleep);
                } else {
                    self.transfer = None;
                    publish(Err(Failure::Transfer));
                }
            }
            byte => {
                if let Some(slot) = self.line.get_mut(length) {
                    *slot = byte;
                }
                self.length = Some((length + 1).min(MAX_LINE_BYTES + 1));
            }
        }
        true
    }

    pub fn dispatch(&mut self, command: Command<'_>, asleep: bool) {
        let result = self.execute(command, asleep);
        publish(result);
        #[cfg(not(feature = "trmnl-x"))]
        if matches!(result, Ok(Report::Installed | Report::Removed)) {
            self.report_status();
        }
    }

    fn execute(&mut self, command: Command<'_>, asleep: bool) -> Result<Report, Failure> {
        match command {
            Command::Catalog => self.catalog(),
            Command::Begin(id, expected) => {
                self.transfer = None;
                if !(1..=MAX_MODULE_BYTES).contains(&expected) {
                    return Err(Failure::Transfer);
                }
                let mut image = Vec::new();
                image
                    .try_reserve_exact(expected)
                    .map_err(|_| Failure::Memory)?;
                self.transfer = Some(Transfer {
                    id,
                    expected,
                    image,
                });
                Ok(Report::Received(0))
            }
            Command::Data(encoded) => self.receive(encoded),
            Command::Commit => {
                let transfer = self.transfer.take().ok_or(Failure::Transfer)?;
                if transfer.image.len() != transfer.expected {
                    return Err(Failure::Transfer);
                }
                self.store()?.install(transfer.id, &transfer.image)?;
                Ok(Report::Installed)
            }
            Command::Cancel => {
                self.transfer = None;
                Ok(Report::Canceled)
            }
            Command::Run(_) if asleep || self.transfer.is_some() => Err(Failure::Unavailable),
            Command::Run(id) => {
                crate::report!("{}", Report::Running);
                self.run_foreground(id)
            }
            Command::Close => {
                self.foreground = None;
                Ok(Report::Closed)
            }
            Command::Uninstall(app) if app.is_system() => Err(Failure::Protected),
            Command::Uninstall(AppId::User(id)) => {
                self.transfer = None;
                self.store()?.remove(id).map_err(|_| Failure::Storage)?;
                if self.foreground == Some(id) {
                    self.foreground = None;
                }
                Ok(Report::Removed)
            }
            Command::Uninstall(_) => Err(Failure::Protected),
        }
    }

    fn run_foreground(&mut self, id: UserAppId) -> Result<Report, Failure> {
        self.foreground = None;
        let image = self.image(id)?.ok_or(Failure::Unavailable)?;
        Ok(match wasm::run(&image, true) {
            Ok(output) => {
                if let Some(page) = &output.page {
                    crate::report!("{}", app_ui::Report::Page(page));
                    if output.reads_time && output.value == 0 {
                        self.foreground = Some(id);
                    }
                }
                if let Some(toast) = &output.toast {
                    crate::report!("{}", app_ui::Report::Toast(toast));
                }
                Report::Result(output.value)
            }
            Err(reason) => Report::Fault(reason),
        })
    }

    fn receive(&mut self, encoded: &str) -> Result<Report, Failure> {
        let mut transfer = self.transfer.take().ok_or(Failure::Transfer)?;
        let count = encoded.len() / 2;
        if count == 0
            || count > LOAD_CHUNK_BYTES
            || encoded.len() % 2 != 0
            || !encoded.bytes().all(|byte| byte.is_ascii_hexdigit())
            || count > transfer.expected - transfer.image.len()
        {
            return Err(Failure::Transfer);
        }
        for offset in (0..encoded.len()).step_by(2) {
            transfer.image.push(
                u8::from_str_radix(&encoded[offset..offset + 2], 16)
                    .map_err(|_| Failure::Transfer)?,
            );
        }
        let received = transfer.image.len();
        self.transfer = Some(transfer);
        Ok(Report::Received(received))
    }

    fn store(&self) -> Result<&AppStore, Failure> {
        self.store.as_ref().ok_or(Failure::Storage)
    }

    fn image(&self, id: UserAppId) -> Result<Option<Vec<u8>>, Failure> {
        self.store()?.load(id).map_err(|_| Failure::Storage)
    }

    pub fn installed(&self) -> Result<Vec<UserAppId>, Failure> {
        self.store()?.catalog().map_err(|_| Failure::Storage)
    }

    fn catalog(&self) -> Result<Report, Failure> {
        let catalog = self.installed()?;
        crate::report!("{}", Report::CatalogStart(catalog.len()));
        for id in catalog {
            crate::report!("{}", Report::CatalogEntry(id));
        }
        Ok(Report::CatalogEnd)
    }
}

fn publish(result: Result<Report, Failure>) {
    crate::report!("{}", result.unwrap_or_else(Report::Rejected));
}
