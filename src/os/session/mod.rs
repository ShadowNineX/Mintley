//! Mintley's interactive OS session. Inputs come from the touchbar or keys,
//! reports come from services, and only the active view produces frames.
//! Window handles, UART and wall clocks belong to the platform adapter.

mod frame;
mod input;
mod launcher;
#[cfg(test)]
#[path = "../../../tests/os/session.rs"]
mod tests;

use std::time::Duration;

use crate::apps::settings::Settings;
use crate::apps::trmnl::presentation::Trmnl;
use crate::os::{
    app_ui::{Page, Toast},
    apps::{self, AppId, UserAppId},
    status::DeviceStatus,
    timer::View,
};

pub use frame::Frame;
pub use input::Effect;
use launcher::Launcher;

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
    Timer(Origin),
    Player(Origin),
    Guest(UserAppId),
    Remove(UserAppId),
}

/// Settings can cover an existing app without losing its page or focus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Layer {
    #[default]
    Foreground,
    Settings,
    Storage,
    TrmnlSettings,
    ConfirmFlash,
    FlashMode,
}

#[derive(Default)]
pub struct Session {
    scene: Scene,
    layer: Layer,
    wifi_caller: Option<Layer>,
    launcher: Launcher,
    settings: Settings,
    requested_resources: bool,
    trmnl: Trmnl,
    guest: Option<Box<Page>>,
    timer: View,
    status: DeviceStatus,
    toast: Option<(Box<Toast>, Duration)>,
    asleep: bool,
    dirty: bool,
    status_dirty: bool,
    presented: Option<(Scene, Layer)>,
}

impl Session {
    pub fn navigating(&self) -> bool {
        !self.asleep
            && match self.layer {
                Layer::Settings | Layer::TrmnlSettings | Layer::Storage => true,
                Layer::Foreground => matches!(self.scene, Scene::Home | Scene::Apps),
                Layer::ConfirmFlash | Layer::FlashMode => false,
            }
    }

    /// Only platforms with an onboard ROM download mode expose this action.
    pub fn enable_flash_mode(&mut self) {
        self.settings.flash_mode = true;
    }

    pub fn flash_mode_feedback(&mut self, ready: bool) {
        self.layer = if ready {
            Layer::FlashMode
        } else {
            Layer::Settings
        };
        self.dirty = true;
    }

    pub fn typing(&self) -> bool {
        self.layer == Layer::Settings && self.settings.typing()
    }

    fn shows_resources(&self) -> bool {
        self.layer == Layer::Storage || (self.layer == Layer::Settings && self.settings.at_root())
    }

    pub fn take_resource_request(&mut self) -> bool {
        let visible = !self.asleep && self.shows_resources();
        let request = visible && !self.requested_resources;
        self.requested_resources = visible;
        request
    }

    pub fn resources(&mut self, snapshot: crate::os::resources::Resources) {
        if self.settings.resources != Some(snapshot) {
            self.settings.resources = Some(snapshot);
            self.dirty |= self.shows_resources();
        }
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    pub fn set_asleep(&mut self, asleep: bool) {
        self.asleep = asleep;
    }

    pub fn set_available(&mut self, available: bool) {
        if self.settings.set_available(available) {
            self.dirty |= self.shows_radio()
                || (self.layer == Layer::Foreground && self.scene == Scene::Apps);
        }
    }

    fn needs_firmware(&self) -> bool {
        !self.settings.available()
            && match self.scene {
                Scene::Home => self.launcher.home_action() == launcher::Action::Open(AppId::Trmnl),
                Scene::Apps => self.launcher.focused_app() == AppId::Trmnl,
                _ => false,
            }
    }

    pub fn clock_visible(&self) -> bool {
        self.status.minute.is_some()
            && !(self.layer == Layer::Foreground
                && matches!(self.scene, Scene::Player(_))
                && self.trmnl.fullscreen())
    }

    pub fn set_navigation_hidden(&mut self, hidden: bool) {
        if self.settings.navigation_hidden != hidden {
            self.settings.navigation_hidden = hidden;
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
            let fullscreen = self.trmnl.fullscreen();
            let link_changed = self.status.wifi_online() != status.wifi_online();
            self.trmnl.set_wifi_online(status.wifi_online());
            self.status = status;
            if self.layer == Layer::Foreground && matches!(self.scene, Scene::Player(_)) {
                self.dirty |= link_changed && !(fullscreen && self.trmnl.fullscreen());
                self.status_dirty |= !self.trmnl.fullscreen();
            } else {
                self.dirty = true;
            }
        }
    }

    pub fn timer(&mut self, view: View) {
        if self.timer != view {
            self.timer = view;
            self.dirty |= self.layer == Layer::Foreground
                && matches!(self.scene, Scene::Home | Scene::Timer(_));
        }
    }

    fn shows_radio(&self) -> bool {
        self.layer == Layer::Settings
            || (self.layer == Layer::Foreground && self.scene == Scene::Home)
    }

    pub fn radio(&mut self, report: crate::apps::settings::Report) {
        if self.settings.update(report) {
            self.dirty |= self.shows_radio();
        }
    }

    pub fn trmnl_frame(&mut self, frame: crate::apps::trmnl::Frame) {
        self.trmnl.set_frame(frame);
        self.dirty |= self.layer == Layer::Foreground && matches!(self.scene, Scene::Player(_));
    }

    pub fn trmnl(&mut self, report: crate::apps::trmnl::wire::Report) {
        if self.trmnl.update(report) {
            self.dirty |= self.layer == Layer::TrmnlSettings
                || (self.layer == Layer::Foreground && matches!(self.scene, Scene::Player(_)));
        }
    }

    pub fn page(&mut self, page: Box<Page>) {
        if matches!(self.scene, Scene::Guest(_)) && self.guest.as_ref() != Some(&page) {
            self.guest = Some(page);
            self.dirty |= self.layer == Layer::Foreground;
        }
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
        // A catalog can also change through SSH. Never leave a stale confirmation
        // or a removed guest on screen once the complete catalog has arrived.
        let leave = match self.scene {
            Scene::Guest(id) | Scene::Remove(id) if report == Report::CatalogEnd => {
                !self.launcher.contains(id)
            }
            Scene::Guest(_) => {
                matches!(report, Report::Fault(_) | Report::Rejected(_))
                    || (self.guest.is_none() && matches!(report, Report::Result(_)))
            }
            _ => false,
        };
        if leave {
            self.scene = Scene::Apps;
            self.guest = None;
        }
        self.dirty |=
            self.layer == Layer::Foreground && matches!(self.scene, Scene::Home | Scene::Apps);
    }
}
