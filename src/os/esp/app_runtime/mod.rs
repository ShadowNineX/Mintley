use crate::reports::{self, Event};
use mintley::os::apps::{AppId, Command, Failure, GuestLaunch, GuestReport, Report, UserAppId};
use mintley::os::package::Upload;

pub(crate) mod access;
mod interactive;
mod io;
mod jobs;
pub(super) mod store;
mod wasm;

use self::store::AppStore;

pub(super) fn run_background(store: &AppStore, id: UserAppId) -> Result<i32, Failure> {
    let app = store
        .load_installed(id)
        .map_err(|_| Failure::Storage)?
        .ok_or(Failure::Unavailable)?;
    let output = wasm::run(&app.image, false)?;
    if let Some(toast) = &output.toast {
        let request = mintley::api::request::Request::new(
            1,
            mintley::api::Permission::Notifications,
            toast.text().as_bytes(),
        )
        .ok_or(Failure::Invalid)?;
        store
            .with_subject(id, app.subject(), || {
                Ok(access::execute(app.subject(), &request, false))
            })
            .map_err(|_| Failure::Unavailable)?
            .map_err(|_| Failure::Protected)?;
    }
    Ok(output.value)
}

#[cfg(not(feature = "trmnl-x"))]
const MAX_LINE_BYTES: usize = 200;

fn now_ms() -> u64 {
    unsafe { esp_idf_sys::esp_timer_get_time() as u64 / 1000 }
}

pub struct AppHost {
    workers: io::Pool,
    interaction: interactive::Interaction,
    jobs: jobs::Jobs,
    store: Option<AppStore>,
    #[cfg(not(feature = "trmnl-x"))]
    line: [u8; MAX_LINE_BYTES],
    #[cfg(not(feature = "trmnl-x"))]
    length: Option<usize>,
    transfer: Upload,
    foreground: Option<(UserAppId, Option<GuestLaunch>)>,
    minute: Option<u16>,
}

impl AppHost {
    /// Only the main loop can enqueue calls on either pool. Check both even
    /// after a service stops and discards its pending response.
    pub(crate) fn io_idle(&self) -> bool {
        self.workers.is_idle() && self.jobs.io_idle()
    }

    pub fn open() -> Self {
        let store = AppStore::open()
            .inspect_err(|error| eprintln!("App storage: {error}"))
            .ok();
        if let Some(store) = &store
            && let Err(error) = store.sync_launchers()
        {
            eprintln!("App launchers: {error}");
        }
        Self {
            workers: io::Pool::new("app-io", 16 * 1024),
            interaction: interactive::Interaction::default(),
            jobs: jobs::Jobs::new(),
            store,
            #[cfg(not(feature = "trmnl-x"))]
            line: [0; MAX_LINE_BYTES],
            #[cfg(not(feature = "trmnl-x"))]
            length: None,
            transfer: Upload::default(),
            foreground: None,
            minute: None,
        }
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
        if let Some((id, launch)) = self.foreground
            && self.interaction.visible() == Some(id)
            && !self.transfer.active()
        {
            self.launch(id, launch, false);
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
                if !asleep && line.is_some_and(|line| self.access_command(line)) {
                    return true;
                }
                if let Some(command) = line.and_then(mintley::os::apps::decode_command) {
                    self.dispatch(command, asleep);
                } else {
                    self.transfer.cancel();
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
        match command {
            Command::Launch(launch) => return self.dispatch_guest(launch.id, Some(launch), asleep),
            #[cfg(not(feature = "trmnl-x"))]
            Command::Run(id) => return self.dispatch_guest(id, None, asleep),
            #[cfg(feature = "trmnl-x")]
            Command::Run(_) => return,
            _ => (),
        }
        let result = self.execute(command);
        publish(result);
        #[cfg(not(feature = "trmnl-x"))]
        if matches!(result, Ok(Report::Installed))
            || matches!(command, Command::Uninstall(AppId::User(_)))
        {
            self.report_status();
        }
    }

    fn dispatch_guest(&mut self, id: UserAppId, launch: Option<GuestLaunch>, asleep: bool) {
        if asleep || self.transfer.active() {
            return reports::guest(launch, GuestReport::Rejected(Failure::Unavailable));
        }
        reports::guest(launch, GuestReport::Running);
        self.launch(id, launch, true);
    }

    fn execute(&mut self, command: Command<'_>) -> Result<Report, Failure> {
        match command {
            Command::Catalog => self.catalog(),
            Command::Begin(id, expected) => {
                self.transfer.begin(id, expected)?;
                Ok(Report::Received(0))
            }
            Command::Data(encoded) => self.transfer.receive(encoded).map(Report::Received),
            Command::Commit => {
                let (id, image) = self.transfer.finish()?;
                self.store()?.install(id, &image)?;
                self.packages_changed();
                Ok(Report::Installed)
            }
            Command::Cancel => {
                self.transfer.cancel();
                Ok(Report::Canceled)
            }
            Command::Launch(_) | Command::Run(_) => Err(Failure::Unavailable),
            Command::Close => {
                self.close_guest();
                Ok(Report::Closed)
            }
            Command::Uninstall(app) if app.is_system() => Err(Failure::Protected),
            Command::Uninstall(AppId::User(id)) => {
                self.transfer.cancel();
                // A failed cleanup may already have hidden the package behind
                // its durable removal marker. Cancel the old instance either way.
                let result = self.store()?.remove(id);
                self.invalidate(id);
                if self.foreground.is_some_and(|(active, _)| active == id) {
                    self.foreground = None;
                }
                result
                    .map(|()| Report::Removed)
                    .map_err(|_| Failure::Storage)
            }
            Command::Uninstall(_) => Err(Failure::Protected),
        }
    }

    fn store(&self) -> Result<&AppStore, Failure> {
        self.store.as_ref().ok_or(Failure::Storage)
    }

    pub fn installed(&self) -> Result<Vec<UserAppId>, Failure> {
        self.store()?.catalog().map_err(|_| Failure::Storage)
    }

    fn catalog(&self) -> Result<Report, Failure> {
        let catalog = self.installed()?;
        reports::publish(Event::App(Report::CatalogStart(catalog.len())));
        for id in catalog {
            reports::publish(Event::App(Report::CatalogEntry(id)));
        }
        Ok(Report::CatalogEnd)
    }
}

fn publish(result: Result<Report, Failure>) {
    reports::publish(Event::App(result.unwrap_or_else(Report::Rejected)));
}
