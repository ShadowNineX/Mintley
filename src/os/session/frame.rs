use std::time::Duration;

use crate::os::{apps::AppId, status::DeviceStatus};
use crate::ui::{AppView, AppsView, HomeView, Screen};

use super::{Layer, Scene, Session, launcher::app_label};

pub struct Frame<'a> {
    pub screen: Screen<'a>,
    pub status: DeviceStatus,
    pub toast: &'a str,
    pub scene_changed: bool,
    pub navigation_hidden: bool,
    pub status_only: bool,
}

impl Session {
    /// Coalesce input and service reports into one useful e-paper update.
    /// Keep pending changes through sleep. The panel retains its last image.
    pub fn next_frame(&mut self, now: Duration) -> Option<Frame<'_>> {
        if self.asleep {
            return None;
        }
        if self.toast.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.toast = None;
            self.dirty = true;
        }
        let visible = (self.scene, self.layer);
        let scene_changed = self.presented != Some(visible);
        if !scene_changed && !self.dirty && !self.status_dirty {
            return None;
        }
        let status_only = self.status_dirty && !scene_changed && !self.dirty;
        self.status_dirty = false;
        self.presented = Some(visible);
        self.dirty = false;
        let screen = match self.layer {
            Layer::Settings => {
                let mut view = self.settings.view();
                if self.wifi_caller.is_some()
                    && !self.typing()
                    && let Some(back) = view.controls.first_mut()
                {
                    back.label = "Back to app".into();
                }
                Screen::Settings(view)
            }
            Layer::Storage => Screen::Settings(self.settings.storage_view()),
            Layer::ConfirmFlash => Screen::App(AppView {
                title: "Enter flash mode?".into(),
                message: "Mintley will restart into the USB bootloader. Your files stay on the device.",
                bitmap: None,
                fullscreen: false,
                controls: ["Cancel", "Restart", ""],
            }),
            Layer::FlashMode => Screen::Flash,
            Layer::TrmnlSettings => {
                let back = if matches!(self.scene, Scene::Player(_)) {
                    "Back to playlist"
                } else {
                    "Back to Settings"
                };
                Screen::Settings(self.trmnl.settings_view(back))
            }
            Layer::Foreground => self.foreground(),
        };
        Some(Frame {
            scene_changed,
            navigation_hidden: self.settings.navigation_hidden,
            status_only,
            screen,
            status: self.status,
            toast: self.toast.as_ref().map_or("", |(toast, _)| toast.text()),
        })
    }

    fn foreground(&self) -> Screen<'_> {
        let launcher = &self.launcher;
        let status = if self.needs_firmware() {
            "TRMNL needs a running ESP32-S3."
        } else {
            launcher.status()
        };
        match self.scene {
            Scene::Home => {
                let (wifi, bluetooth) = self.settings.radio_summaries();
                Screen::Home(HomeView {
                    status,
                    can_open: !self.needs_firmware(),
                    focus: launcher.home_focus(),
                    entries: launcher.home_entries(),
                    app_count: launcher.app_count(),
                    timer: self.timer,
                    wifi,
                    bluetooth,
                })
            }
            Scene::Apps => {
                let (page, pages) = launcher.page();
                Screen::Apps(AppsView {
                    entries: launcher.app_entries(),
                    status,
                    focus: launcher.app_focus(),
                    page: (page + 1) as i32,
                    pages: pages as i32,
                    can_open: launcher.can_open() && !self.needs_firmware(),
                    can_remove: launcher.can_open() && !launcher.focused_app().is_system(),
                })
            }
            Scene::Timer(_) => Screen::Timer(self.timer),
            Scene::Player(origin) => Screen::App(self.trmnl.view(origin.label())),
            Scene::Guest(id) => {
                let (title, message) = match &self.guest {
                    Some(page) => (page.title().to_owned(), page.body()),
                    None => (app_label(AppId::User(id)), "Opening app…"),
                };
                Screen::App(AppView {
                    title,
                    message,
                    bitmap: None,
                    fullscreen: false,
                    controls: ["Apps", "", ""],
                })
            }
            Scene::Remove(id) => Screen::App(AppView {
                title: format!("Remove {}?", app_label(AppId::User(id))),
                message: "You can reinstall this app from its package.",
                bitmap: None,
                fullscreen: false,
                controls: ["Cancel", "Remove", ""],
            }),
        }
    }
}
