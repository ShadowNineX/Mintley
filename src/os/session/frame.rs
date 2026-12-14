use std::time::Duration;

use crate::drivers::display::FrameUpdate;
use crate::os::{apps::AppId, clock::TimeFormat, status::DeviceStatus};
use crate::ui::{AppView, AppsView, HomeView, Screen};

use super::{BuiltinView, Layer, Scene, Session, launcher::app_label};

pub struct Frame<'a> {
    pub screen: Screen<'a>,
    pub status: DeviceStatus,
    pub time_format: TimeFormat,
    pub toast: &'a str,
    pub update: FrameUpdate,
    pub navigation_hidden: bool,
    pub status_only: bool,
}

impl Session {
    fn system_name(&self) -> String {
        format!(
            "{} · Mintley {}",
            self.model.unwrap_or("Simulator"),
            env!("CARGO_PKG_VERSION")
        )
    }

    fn wifi_address(&self) -> String {
        if !self.status.wifi_online() {
            return "Offline".into();
        }
        self.settings()
            .wifi_address()
            .map_or_else(|| "Unavailable".into(), |address| address.to_string())
    }

    fn device_overview(&self) -> Screen<'_> {
        use crate::os::ssh::State;
        let (wifi, bluetooth) = self.settings().radio_summaries();
        let ssh = match self.settings().ssh_state {
            State::Off => "Off",
            State::On => "On",
            State::Starting => "Starting…",
            State::Stopping => "Stopping…",
            State::NeedsKey => "Setup required",
            State::Failed => "Unavailable",
        };
        let details = crate::ui::DeviceDetails {
            system: self.system_name().into(),
            wifi: wifi.into(),
            ip: self.wifi_address().into(),
            bluetooth: bluetooth.into(),
            ssh: ssh.into(),
        };
        let storage = crate::ui::SettingsView::from(self.settings().storage_view());
        Screen::DeviceStatus(details, storage.usage)
    }

    /// Coalesce input and service reports into one useful e-paper update.
    /// Keep pending changes through sleep. The panel retains its last image.
    pub fn next_frame(&mut self, now: Duration) -> Option<Frame<'_>> {
        if self.asleep {
            return None;
        }
        let time_format = self.time_format();
        if self.clock_alert_active() {
            let view = self.builtins.clock.take_alert_view()?;
            self.presented = None;
            if let Some(prompt) = &mut self.permission {
                prompt.shown = false;
            }
            if let Some(pairing) = &mut self.pairing {
                pairing.disarm();
            }
            return Some(Frame {
                screen: Screen::Clock(view),
                status: self.status,
                time_format,
                toast: "",
                update: FrameUpdate::Alert,
                navigation_hidden: false,
                status_only: false,
            });
        }
        if self.permission.is_some() {
            return self.permission_frame(time_format);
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
        let readings_changed = self.status_dirty && !scene_changed && !self.dirty;
        let widgets = readings_changed
            && matches!(
                visible,
                (
                    Scene::Home | Scene::Builtin(AppId::Clock, _),
                    Layer::Foreground
                )
            );
        let status_only = readings_changed && !widgets;
        self.status_dirty = false;
        self.presented = Some(visible);
        self.dirty = false;
        let update = match (scene_changed, self.active_builtin()) {
            (true, Some(id))
                if self
                    .builtins
                    .get(id)
                    .is_some_and(|entry| entry.app.clean_on_enter()) =>
            {
                FrameUpdate::Clean
            }
            (true, _) => FrameUpdate::Scene,
            (false, _) if widgets => FrameUpdate::Widgets,
            (false, _) => FrameUpdate::Content,
        };
        let navigation_hidden = self.settings().navigation_hidden
            && !matches!(self.layer, Layer::Pairing | Layer::ConfirmForgetPairings);
        let screen = match self.layer {
            Layer::Builtin(id) => {
                let back = if id == AppId::Settings && self.wifi_caller.is_some() {
                    "Back to app"
                } else {
                    "Back"
                };
                self.builtin_screen(id, back)
            }
            Layer::DeviceStatus => self.device_overview(),
            Layer::Storage => Screen::Settings(self.settings().storage_view().into()),
            Layer::Access => Screen::Settings(self.access_view().into()),
            Layer::Startup => Screen::Settings(self.startup_view().into()),
            Layer::HomeEditor => Screen::Settings(self.home_editor_view().into()),
            Layer::Hostname => Screen::Settings(
                self.hostname_editor
                    .as_ref()
                    .map_or_else(Default::default, super::hostname::Editor::view)
                    .into(),
            ),
            Layer::Pairing => self.pairing.as_mut().expect("pending pairing").screen(),
            Layer::ConfirmForgetPairings => Screen::App(AppView {
                title: "Forget Bluetooth pairings?".into(),
                message: "Devices will need to pair again before connecting to Mintley.",
                bitmap: None,
                fullscreen: false,
                controls: ["Cancel", "", "Forget"],
            }),
            Layer::SshSetup => Screen::SshSetup(self.ssh_code.as_deref().unwrap_or("")),
            Layer::ConfirmSshReset => Screen::App(AppView {
                title: "Reset SSH password?".into(),
                message: "The old password stays active until its replacement is saved. Existing SSH keys remain unchanged.",
                bitmap: None,
                fullscreen: false,
                controls: ["Cancel", "Reset", ""],
            }),
            Layer::ConfirmFlash => Screen::App(AppView {
                title: "Enter flash mode?".into(),
                message: "Mintley will restart into the USB bootloader. Your files stay on the device.",
                bitmap: None,
                fullscreen: false,
                controls: ["Cancel", "Restart", ""],
            }),
            Layer::FlashMode => Screen::Flash,
            Layer::TrmnlSettings => {
                let back = if self.trmnl_is_open() {
                    "Back to playlist"
                } else {
                    "Back to Settings"
                };
                let trmnl = self.builtins.trmnl();
                let mut view = trmnl.settings_view(back);
                if trmnl.showing_device() {
                    // Compose local readings in the OS. They stay outside the
                    // playlist service and the optional account request.
                    let battery = self
                        .status
                        .battery
                        .map_or_else(|| "Unavailable".to_owned(), |value| format!("{value}%"));
                    let local = [
                        ("System", self.system_name()),
                        (
                            "Display",
                            format!(
                                "{} × {}",
                                crate::drivers::display::WIDTH,
                                crate::drivers::display::HEIGHT
                            ),
                        ),
                        ("Battery", battery),
                        ("Wi-Fi IP address", self.wifi_address()),
                    ];
                    view.entries.splice(
                        0..0,
                        local
                            .into_iter()
                            .map(|(label, detail)| crate::apps::views::Control {
                                label: label.to_owned(),
                                detail,
                                action: -1,
                                ..Default::default()
                            }),
                    );
                }
                Screen::Settings(view.into())
            }
            Layer::Foreground => self.foreground(),
        };
        Some(Frame {
            update,
            navigation_hidden,
            status_only,
            screen,
            status: self.status,
            time_format,
            toast: self.toast.as_ref().map_or("", |(toast, _)| toast.text()),
        })
    }

    fn permission_frame(&mut self, time_format: TimeFormat) -> Option<Frame<'_>> {
        let prompt = self.permission.as_mut()?;
        if prompt.shown {
            return None;
        }
        prompt.shown = true;
        Some(Frame {
            screen: Screen::App(AppView {
                title: "Permission request".into(),
                message: &prompt.description,
                bitmap: None,
                fullscreen: false,
                controls: ["Deny", "While open", "Always allow"],
            }),
            status: self.status,
            time_format,
            toast: "",
            update: FrameUpdate::Scene,
            navigation_hidden: false,
            status_only: false,
        })
    }

    fn builtin_screen(&self, id: AppId, back: &'static str) -> Screen<'_> {
        match self
            .builtins
            .get(id)
            .expect("registered app")
            .app
            .view(back)
        {
            BuiltinView::App(view) => Screen::App(view),
            BuiltinView::Clock(view) => Screen::Clock(view),
            BuiltinView::Focus(view) => Screen::Timer(view),
            BuiltinView::Settings(view) => Screen::Settings(view.into()),
        }
    }

    fn foreground(&self) -> Screen<'_> {
        let launcher = &self.launcher;
        let status = if self.needs_firmware() {
            "TRMNL needs a running ESP32-S3."
        } else {
            launcher.status()
        };
        match self.scene {
            Scene::Home => Screen::Home(HomeView {
                status,
                can_open: self.home_can_open(),
                focus: self.home_focus as i32,
                entries: self.home_entries(),
                app_count: launcher.app_count(),
                startup: self.settings().startup_label.clone(),
                page: self
                    .home
                    .placement(self.home_focus)
                    .map_or(1, |p| p.0 as i32 + 1),
                pages: self
                    .home
                    .len()
                    .checked_sub(1)
                    .and_then(|i| self.home.placement(i))
                    .map_or(1, |p| p.0 as i32 + 1),
            }),
            Scene::Apps => {
                let (page, pages) = launcher.page();
                Screen::Apps(AppsView {
                    entries: launcher.app_entries(),
                    status,
                    focus: launcher.app_focus(),
                    page: (page + 1) as i32,
                    pages: pages as i32,
                    can_open: launcher.can_open() && !self.needs_firmware(),
                    can_remove: launcher.can_open()
                        && !launcher.focused_app().is_system()
                        && !matches!(launcher.focused_app(), AppId::User(id) if launcher.is_builtin(id)),
                })
            }
            Scene::Builtin(id, origin) => self.builtin_screen(id, origin.label()),
            Scene::Guest(launch) => {
                let (title, message) = match &self.guest {
                    Some(page) => (page.title().to_owned(), page.body()),
                    None => (app_label(AppId::User(launch.id)), "Opening app…"),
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
