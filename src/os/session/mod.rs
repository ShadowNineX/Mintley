//! Mintley's interactive OS session. Inputs come from the touchbar or keys,
//! reports come from services, and only the active view produces frames.
//! Window handles, UART and wall clocks belong to the platform adapter.

mod access;
mod clock;
mod frame;
mod home;
mod hostname;
mod input;
mod launcher;
mod pairing;
mod startup;
#[cfg(test)]
#[path = "../../../tests/os/session.rs"]
mod tests;

use std::{any::Any, time::Duration};

use crate::apps::clock::App as ClockApp;
use crate::apps::settings::Settings;
use crate::apps::trmnl::presentation::Trmnl;
use crate::os::{
    app_ui::{Page, Toast},
    apps::{self, AppId, GuestLaunch, GuestReport, UserAppId},
    status::DeviceStatus,
};

pub use frame::Frame;
pub use input::Effect;
use launcher::Launcher;
pub use mintley_api::native::builtin::{
    BuiltinAction, BuiltinApp, BuiltinCommand, BuiltinReport, BuiltinView,
};
use mintley_api::native::{focus::View, settings::Update as SettingsUpdate};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Origin {
    Home,
    Apps,
}

impl Origin {
    fn scene(self) -> Scene {
        match self {
            Self::Home => Scene::Home,
            Self::Apps => Scene::Apps,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Home => "Home",
            Self::Apps => "Apps",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Scene {
    #[default]
    Home,
    Apps,
    Guest(GuestLaunch),
    Builtin(AppId, Origin),
    Remove(UserAppId),
}

/// A built-in can cover an existing app without losing its page or focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Layer {
    #[default]
    Foreground,
    Builtin(AppId),
    DeviceStatus,
    Storage,
    Access,
    Startup,
    HomeEditor,
    Hostname,
    Pairing,
    ConfirmForgetPairings,
    SshSetup,
    ConfirmSshReset,
    TrmnlSettings,
    ConfirmFlash,
    FlashMode,
}

impl Layer {
    const SETTINGS: Self = Self::Builtin(AppId::Settings);
}

#[derive(Default)]
pub struct Session {
    model: Option<&'static str>,
    scene: Scene,
    layer: Layer,
    wifi_caller: Option<Layer>,
    launcher: Launcher,
    builtins: Builtins,
    permission: Option<PermissionPrompt>,
    pairing: Option<pairing::Pairing>,
    last_pairing_id: u32,
    access: access::Access,
    startup: Option<AppId>,
    startup_picker: startup::StartupPicker,
    home: crate::os::home::Layout,
    home_focus: usize,
    home_editor: home::HomeEditor,
    hostname_editor: Option<hostname::Editor>,
    ssh_code: Option<String>,
    boot_called: bool,
    boot_pending: Option<GuestLaunch>,
    requested_resources: bool,
    last_guest_launch: u64,
    guest: Option<Box<Page>>,
    clock_elapsed: Duration,
    wake_requested: bool,
    status: DeviceStatus,
    toast: Option<(Box<Toast>, Duration)>,
    asleep: bool,
    dirty: bool,
    status_dirty: bool,
    presented: Option<(Scene, Layer)>,
}

struct PermissionPrompt {
    prompt: crate::os::permissions::Prompt,
    description: String,
    scene: Scene,
    layer: Layer,
    shown: bool,
}

struct RegisteredBuiltin {
    id: AppId,
    app: Box<dyn BuiltinApp>,
    command: Box<dyn FnMut(u32) -> Option<String>>,
}

struct Builtins {
    apps: Vec<RegisteredBuiltin>,
    clock: ClockApp,
}

impl Default for Builtins {
    fn default() -> Self {
        let clock = ClockApp::default();
        let mut builtins = Self {
            apps: Vec::new(),
            clock: clock.clone(),
        };
        builtins.register(
            AppId::FocusTimer,
            Box::new(crate::apps::focus::App::default()),
            |_| None,
        );
        builtins.register(AppId::Clock, Box::new(clock), |_| None);
        builtins.register(AppId::Settings, Box::<Settings>::default(), |_| None);
        builtins.register(AppId::Trmnl, Box::<Trmnl>::default(), |_| None);
        builtins
    }
}

impl Builtins {
    fn register(
        &mut self,
        id: AppId,
        app: Box<dyn BuiltinApp>,
        command: impl FnMut(u32) -> Option<String> + 'static,
    ) {
        self.apps.push(RegisteredBuiltin {
            id,
            app,
            command: Box::new(command),
        });
    }

    fn get(&self, id: AppId) -> Option<&RegisteredBuiltin> {
        self.apps.iter().find(|entry| entry.id == id)
    }

    fn get_mut(&mut self, id: AppId) -> Option<&mut RegisteredBuiltin> {
        self.apps.iter_mut().find(|entry| entry.id == id)
    }

    fn settings(&self) -> &Settings {
        let entry = self.get(AppId::Settings).expect("registered Settings app");
        (entry.app.as_ref() as &dyn Any)
            .downcast_ref()
            .expect("Settings presentation")
    }

    fn settings_mut(&mut self) -> &mut Settings {
        let entry = self
            .get_mut(AppId::Settings)
            .expect("registered Settings app");
        (entry.app.as_mut() as &mut dyn Any)
            .downcast_mut()
            .expect("Settings presentation")
    }

    fn trmnl(&self) -> &Trmnl {
        let entry = self.get(AppId::Trmnl).expect("registered TRMNL app");
        (entry.app.as_ref() as &dyn Any)
            .downcast_ref()
            .expect("TRMNL presentation")
    }

    fn trmnl_mut(&mut self) -> &mut Trmnl {
        let entry = self.get_mut(AppId::Trmnl).expect("registered TRMNL app");
        (entry.app.as_mut() as &mut dyn Any)
            .downcast_mut()
            .expect("TRMNL presentation")
    }
}

impl Session {
    pub fn on_device(model: &'static str) -> Self {
        let mut session = Self {
            model: Some(model),
            ..Self::default()
        };
        session.hostname_saved(mintley_api::native::hostname::Hostname::for_device(model));
        session
    }

    pub(super) fn settings(&self) -> &Settings {
        self.builtins.settings()
    }

    pub(super) fn settings_report(&mut self, report: SettingsUpdate) -> bool {
        self.deliver_builtin_report(AppId::Settings, BuiltinReport::Settings(report))
            .expect("registered Settings app")
    }

    fn active_builtin(&self) -> Option<AppId> {
        match (self.layer, self.scene) {
            (Layer::Builtin(id), _) | (Layer::Foreground, Scene::Builtin(id, _)) => Some(id),
            _ => None,
        }
    }

    /// Display a prompt only for the currently foreground app. The host binds
    /// its token to the exact installation and cancels rejected requests.
    pub fn permission(&mut self, prompt: crate::os::permissions::Prompt) -> bool {
        let active = match (self.layer, self.scene) {
            (Layer::Foreground, Scene::Guest(launch)) => Some(AppId::User(launch.id)),
            (Layer::Foreground, Scene::Builtin(id, _)) | (Layer::Builtin(id), _) => Some(id),
            (Layer::TrmnlSettings, _) => Some(AppId::Trmnl),
            _ => None,
        };
        if self.permission.is_some()
            || self.builtins.clock.alert()
            || active != Some(prompt.app)
            || self.asleep
            || prompt.token == 0
            || !prompt.scope.valid_for_app(prompt.app, prompt.permission)
        {
            return false;
        }
        self.permission = Some(PermissionPrompt {
            prompt,
            description: prompt.description(),
            scene: self.scene,
            layer: self.layer,
            shown: false,
        });
        self.dirty = true;
        true
    }
    pub fn dismiss_permission(&mut self, token: u64) {
        if self
            .permission
            .as_ref()
            .is_some_and(|p| p.prompt.token == token)
        {
            self.permission = None;
            self.presented = None;
            self.dirty = true;
        }
    }

    /// Register a native app alongside its trusted host command handler.
    /// The handler must return promptly. It may return an immediate report
    /// or let a service deliver one later through `builtin_report`.
    pub fn register_builtin(
        &mut self,
        app: Box<dyn BuiltinApp>,
        command: impl FnMut(u32) -> Option<String> + 'static,
    ) -> bool {
        let AppId::User(id) = app.id() else {
            return false;
        };
        if !self.launcher.register_builtin(id, app.title().to_owned()) {
            return false;
        }
        self.builtins.register(AppId::User(id), app, command);
        self.dirty = true;
        true
    }

    /// Run a command only through the handler registered for its originating app.
    pub fn dispatch_builtin(&mut self, id: AppId, command: u32) -> bool {
        let Some(entry) = self.builtins.get_mut(id) else {
            return false;
        };
        if let Some(report) = (entry.command)(command) {
            self.builtin_report(id, BuiltinReport::Text(&report));
        }
        true
    }

    /// Deliver a host report to its registered recipient, even while covered.
    pub fn builtin_report(&mut self, id: AppId, report: BuiltinReport<'_>) -> bool {
        let Some(changed) = self.deliver_builtin_report(id, report) else {
            return false;
        };
        if changed {
            self.dirty |= self.active_builtin() == Some(id)
                || (id == AppId::FocusTimer
                    && self.layer == Layer::Foreground
                    && self.scene == Scene::Home
                    && self.home.position(crate::os::home::Kind::Focus).is_some());
        }
        true
    }

    fn deliver_builtin_report(&mut self, id: AppId, report: BuiltinReport<'_>) -> Option<bool> {
        self.builtins
            .get_mut(id)
            .map(|entry| entry.app.report(report))
    }
    /// Old taps must not accept a prompt that was still being drawn.
    pub fn requires_fresh_input(&self) -> bool {
        if self.clock_alert_active() {
            // Snooze and Dismiss were already visible before a repeat flash.
            return !self.builtins.clock.alert_shown();
        }
        self.permission.is_some()
            || matches!(
                self.layer,
                Layer::ConfirmSshReset | Layer::ConfirmFlash | Layer::ConfirmForgetPairings
            )
            || (self.layer == Layer::Pairing
                && self
                    .pairing
                    .as_ref()
                    .is_some_and(pairing::Pairing::needs_confirmation))
            || (self.layer == Layer::Access && self.access.choosing())
            || (self.layer == Layer::Foreground && matches!(self.scene, Scene::Remove(_)))
    }

    pub fn navigating(&self) -> bool {
        !self.asleep
            && !self.builtins.clock.alert()
            && (self.permission.is_some()
                || self.active_builtin().is_some_and(|id| {
                    self.builtins
                        .get(id)
                        .is_some_and(|entry| entry.app.navigation_uses_steps())
                })
                || match self.layer {
                    Layer::DeviceStatus
                    | Layer::TrmnlSettings
                    | Layer::Storage
                    | Layer::Access
                    | Layer::Startup
                    | Layer::HomeEditor
                    | Layer::Hostname
                    | Layer::SshSetup
                    | Layer::ConfirmSshReset => true,
                    Layer::Foreground => matches!(self.scene, Scene::Home | Scene::Apps),
                    Layer::Builtin(_)
                    | Layer::Pairing
                    | Layer::ConfirmForgetPairings
                    | Layer::ConfirmFlash
                    | Layer::FlashMode => false,
                })
    }

    /// Only platforms with an onboard ROM download mode expose this action.
    pub fn enable_flash_mode(&mut self) {
        self.settings_report(SettingsUpdate::EnableFlashMode);
    }

    pub fn flash_mode_feedback(&mut self, ready: bool) {
        self.layer = if ready {
            Layer::FlashMode
        } else {
            Layer::SETTINGS
        };
        self.dirty = true;
    }

    pub fn typing(&self) -> bool {
        !self.builtins.clock.alert()
            && (self.layer == Layer::Hostname
                || self.active_builtin().is_some_and(|id| {
                    self.builtins
                        .get(id)
                        .is_some_and(|entry| entry.app.typing())
                }))
    }

    fn shows_resources(&self) -> bool {
        matches!(self.layer, Layer::Storage | Layer::DeviceStatus)
            || (self.layer == Layer::SETTINGS && self.settings().at_root())
    }

    pub fn take_resource_request(&mut self) -> bool {
        let visible = !self.asleep && self.shows_resources();
        let request = visible && !self.requested_resources;
        self.requested_resources = visible;
        request
    }

    pub fn resources(&mut self, snapshot: crate::os::resources::Resources) {
        if self.settings_report(SettingsUpdate::Resources(snapshot)) {
            self.dirty |= self.shows_resources();
        }
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    pub fn set_asleep(&mut self, asleep: bool) {
        if asleep {
            self.dismiss_ssh_setup();
            self.dismiss_bluetooth_prompt();
        }
        if !asleep {
            self.wake_requested = false;
        }
        self.asleep = asleep;
    }

    pub fn set_available(&mut self, available: bool) {
        if !available {
            self.dismiss_bluetooth_prompt();
        }
        if self.settings_report(SettingsUpdate::Available(available)) {
            self.dirty |= self.shows_radio()
                || (self.layer == Layer::Foreground && self.scene == Scene::Apps);
        }
    }

    fn needs_firmware(&self) -> bool {
        !self.settings().available()
            && match self.scene {
                Scene::Home => self
                    .home
                    .get(self.home_focus)
                    .is_some_and(|widget| widget.kind == crate::os::home::Kind::Trmnl),
                Scene::Apps => self.launcher.focused_app() == AppId::Trmnl,
                _ => false,
            }
    }

    /// Only this local layer may receive an SSH enrollment code.
    pub fn ssh_setup_visible(&self) -> bool {
        self.layer == Layer::SshSetup && !self.asleep
    }

    /// Clear the transient setup code and leave its screen before sleep.
    /// A retained e-paper display must be repainted before the host suspends.
    pub fn dismiss_ssh_setup(&mut self) -> bool {
        let open = self.layer == Layer::SshSetup;
        self.ssh_code = None;
        if open {
            self.layer = Layer::SETTINGS;
            self.presented = None;
            self.dirty = true;
        }
        open
    }

    /// Accept a transient code only after the user explicitly opened setup.
    pub fn ssh_setup(&mut self, code: String) {
        if self.layer != Layer::SshSetup || self.asleep {
            return;
        }
        self.ssh_code = (!code.is_empty()
            && code.len() <= 24
            && code.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        .then_some(code);
        self.dirty = true;
    }
    pub fn ssh_status(&mut self, state: crate::os::ssh::State) {
        if matches!(
            state,
            crate::os::ssh::State::Off | crate::os::ssh::State::Failed
        ) {
            self.dismiss_ssh_setup();
        }
        if self.settings_report(SettingsUpdate::Ssh(state)) {
            self.dirty |= matches!(self.layer, Layer::SETTINGS | Layer::DeviceStatus);
        }
    }
    /// An overlay can cover a retained page without closing its app.
    pub fn guest_launch(&self) -> Option<GuestLaunch> {
        match self.scene {
            Scene::Guest(launch) => Some(launch),
            _ => None,
        }
    }

    pub fn guest_foreground(&self) -> Option<UserAppId> {
        self.guest_launch()
            .filter(|_| {
                self.layer == Layer::Foreground && !self.asleep && !self.builtins.clock.alert()
            })
            .map(|launch| launch.id)
    }

    /// Whether TRMNL currently owns the visible foreground or its settings.
    pub fn trmnl_foreground(&self) -> bool {
        !self.asleep
            && !self.builtins.clock.alert()
            && (self.layer == Layer::TrmnlSettings
                || (self.layer == Layer::Foreground && self.trmnl_is_open()))
    }

    fn trmnl_is_open(&self) -> bool {
        matches!(self.scene, Scene::Builtin(AppId::Trmnl, _))
    }

    pub fn clock_visible(&self) -> bool {
        !self.builtins.clock.alert()
            && self.status.minute.is_some()
            && !(self.layer == Layer::Foreground
                && self.trmnl_is_open()
                && self.builtins.trmnl().fullscreen())
    }

    pub fn set_navigation_hidden(&mut self, hidden: bool) {
        if self.settings_report(SettingsUpdate::NavigationHidden(hidden)) {
            self.dirty = true;
        }
    }

    /// Keep the last link indication while both radios are deliberately off.
    /// No app should be told to reconnect on a clock-only wake.
    pub fn timer_status(&mut self, mut status: DeviceStatus) {
        status.wifi_bars = self.status.wifi_bars;
        self.status(status);
    }

    pub fn status(&mut self, status: DeviceStatus) {
        if self.status != status {
            let link_changed = self.status.wifi_online() != status.wifi_online();
            let same_date = self.status.local_day == status.local_day;
            let trmnl = self.builtins.trmnl_mut();
            let was_fullscreen = trmnl.fullscreen();
            trmnl.set_wifi_online(status.wifi_online());
            let fullscreen = trmnl.fullscreen();
            self.status = status;
            if self.layer == Layer::Foreground && self.trmnl_is_open() {
                self.dirty |= link_changed && !(was_fullscreen && fullscreen);
                self.status_dirty |= !fullscreen;
            } else if self.layer == Layer::Foreground
                && matches!(self.scene, Scene::Home | Scene::Builtin(AppId::Clock, _))
                && same_date
            {
                // The time and battery may be inside movable widgets. Render
                // them in place, keeping navigation and layout edits separate.
                self.status_dirty = true;
            } else {
                self.dirty = true;
            }
        }
    }

    pub fn timer(&mut self, view: View) {
        self.builtin_report(AppId::FocusTimer, BuiltinReport::Focus(view));
    }

    fn shows_radio(&self) -> bool {
        matches!(self.layer, Layer::SETTINGS | Layer::DeviceStatus)
            || (self.layer == Layer::TrmnlSettings && self.builtins.trmnl().showing_device())
            || (self.layer == Layer::Foreground && self.scene == Scene::Home)
    }

    pub fn radio(&mut self, report: crate::apps::settings::Report) {
        use crate::apps::settings::Report;
        match report {
            Report::Pairing(id, number) => return self.pairing_number(id, number),
            Report::PairingEnded(id) => return self.pairing_ended(id),
            _ => {}
        }
        if self.settings_report(SettingsUpdate::Radio(report)) {
            self.dirty |= self.shows_radio();
        }
    }

    pub fn trmnl(&mut self, update: crate::apps::trmnl::PlayerUpdate) {
        let frame = matches!(&update, crate::apps::trmnl::PlayerUpdate::Frame(_));
        if self.builtins.trmnl_mut().update(update) {
            self.dirty |= (!frame && self.layer == Layer::TrmnlSettings)
                || (self.layer == Layer::Foreground && self.trmnl_is_open());
        }
    }

    pub fn guest_page(&mut self, launch: GuestLaunch, page: Box<Page>) {
        if self.guest_launch() == Some(launch) && self.guest.as_ref() != Some(&page) {
            self.guest = Some(page);
            self.dirty |= self.layer == Layer::Foreground;
        }
    }

    pub fn guest_report(&mut self, launch: GuestLaunch, report: GuestReport) {
        if self.guest_launch() != Some(launch) {
            return;
        }
        if report == GuestReport::Closed
            && self.permission.as_ref().is_some_and(|pending| {
                pending.scene == Scene::Guest(launch) && pending.layer == Layer::Foreground
            })
        {
            self.permission = None;
        }
        self.launcher.guest(report);
        let leave = matches!(
            report,
            GuestReport::Fault(_) | GuestReport::Rejected(_) | GuestReport::Closed
        ) || (self.guest.is_none() && matches!(report, GuestReport::Result(_)));
        if self.boot_pending == Some(launch) {
            if leave || matches!(report, GuestReport::Result(value) if value != 0) {
                self.boot_failed();
                return;
            }
            if report == GuestReport::Result(0) {
                self.boot_pending = None;
            }
        }
        if leave {
            self.return_from_guest(Scene::Apps);
        }
    }

    fn return_from_guest(&mut self, destination: Scene) {
        self.boot_pending = None;
        self.guest = None;
        self.launcher.cancel_guest();
        self.scene = destination;
        self.dirty |= self.layer == Layer::Foreground;
    }

    pub fn toast(&mut self, toast: Box<Toast>, now: Duration) {
        self.toast = Some((toast, now + Duration::from_secs(4)));
        self.dirty = true;
    }

    pub fn app(&mut self, report: apps::Report) {
        use apps::Report;
        if !self.launcher.update(report) {
            return;
        }
        if report == Report::CatalogEnd {
            self.home_catalog_changed();
            self.startup_catalog_changed();
            self.access_catalog_changed();
            // Catalog changes can also come from the console while a guest
            // or removal confirmation is on screen.
            let target = match self.scene {
                Scene::Guest(launch) => Some(launch.id),
                Scene::Remove(id) => Some(id),
                _ => None,
            };
            if target.is_some_and(|id| !self.launcher.contains(id)) {
                if self.boot_pending.is_some() {
                    self.boot_failed();
                } else {
                    self.return_from_guest(Scene::Apps);
                }
            }
        }
        self.dirty |=
            self.layer == Layer::Foreground && matches!(self.scene, Scene::Home | Scene::Apps);
    }
}
