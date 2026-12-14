mod settings;
use settings::SettingsPage;

#[cfg(test)]
#[path = "../../../tests/apps/trmnl/presentation.rs"]
mod tests;

use crate::trmnl::{
    Frame, PlayerCommand, PlayerUpdate,
    account::DeviceInfo,
    special::Special,
    wire::{AccountStatus, Pairing, Source, Status},
};
use crate::views::AppView;

use mintley_api::native::{
    apps::AppId,
    builtin::{BuiltinAction, BuiltinApp, BuiltinCommand, BuiltinReport, BuiltinView},
    display::Rotation,
    navigation::NavigationInput as Shortcut,
    touch::Zone,
};

pub enum Navigation {
    None,
    Back,
    ConnectWifi,
    Special(Special),
    Command(PlayerCommand),
}

#[derive(Default)]
pub struct Trmnl {
    frame: Option<Frame>,
    status: Status,
    wifi_online: bool,
    source: Source,
    local_seconds: Option<u32>,
    fullscreen: bool,
    background: bool,
    rotation: Rotation,
    pairing: Pairing,
    mac: Option<String>,
    friendly_id: Option<String>,
    device: Option<DeviceInfo>,
    account: AccountStatus,
    page: SettingsPage,
    focus: usize,
    menu_focus: usize,
    player_settings: bool,
}

impl Trmnl {
    pub fn fullscreen(&self) -> bool {
        self.fullscreen
            && !self.needs_wifi()
            && !matches!(
                self.status,
                Status::Setup
                    | Status::Unlinked
                    | Status::Offline
                    | Status::Invalid
                    | Status::ActionFailed
            )
    }

    fn needs_wifi(&self) -> bool {
        self.source.requires_wifi() && !self.wifi_online
    }

    pub fn set_wifi_online(&mut self, online: bool) {
        if self.wifi_online != online {
            self.wifi_online = online;
            if online && self.pairing == Pairing::Offline {
                self.pairing = Pairing::Ready;
            }
            self.repair_focus();
        }
    }

    pub fn update(&mut self, update: PlayerUpdate) -> bool {
        match update {
            PlayerUpdate::State(status) => {
                if self.status == status {
                    return false;
                }
                self.status = status;
            }
            PlayerUpdate::Frame(frame) => self.frame = Some(frame),
            PlayerUpdate::Account(status) => self.account = status,
            PlayerUpdate::Background(enabled) => self.background = enabled,
            PlayerUpdate::ImageRotation(rotation) => self.rotation = rotation,
            PlayerUpdate::Pairing {
                state,
                mac,
                friendly_id,
            } => {
                self.pairing = state;
                self.mac = mac;
                self.friendly_id = friendly_id;
            }
            PlayerUpdate::Device(device) => self.device = Some(device),
            PlayerUpdate::Preferences {
                source,
                seconds,
                fullscreen,
            } => {
                if self.source != source {
                    self.frame = None;
                    self.status = Status::Waiting;
                    self.device = None;
                }
                self.source = source;
                self.local_seconds = Some(seconds);
                self.fullscreen = fullscreen;
            }
        }
        self.repair_focus();
        true
    }

    pub fn view(&self, back: &'static str) -> AppView<'_> {
        let notice = matches!(
            self.status,
            Status::Identified
                | Status::SendRequested
                | Status::ActionFailed
                | Status::Unlinked
                | Status::Setup
        );
        AppView {
            title: if self.status == Status::Identified && self.friendly_id.is_some() {
                self.friendly_id.as_deref().unwrap_or("TRMNL").into()
            } else {
                "TRMNL".into()
            },
            message: if self.needs_wifi() {
                "Connect to Wi-Fi to load your playlist."
            } else if self.status == Status::Identified && self.friendly_id.is_none() {
                "Friendly ID unavailable."
            } else if self.source == Source::Cloud && self.status == Status::Setup {
                "Open Settings to pair this player with TRMNL."
            } else {
                self.status.message()
            },
            bitmap: self
                .frame
                .as_ref()
                .filter(|_| !notice)
                .map(|frame| frame.bitmap().rotated(self.rotation)),
            fullscreen: self.fullscreen(),
            controls: [
                back,
                if self.needs_wifi() {
                    "Connect to Wi-Fi"
                } else if self.status == Status::Setup {
                    "Configure"
                } else if matches!(self.status, Status::Offline | Status::Invalid) {
                    "Retry"
                } else {
                    "Next"
                },
                "Settings",
            ],
        }
    }
}

impl BuiltinApp for Trmnl {
    fn id(&self) -> AppId {
        AppId::Trmnl
    }

    fn title(&self) -> &str {
        AppId::Trmnl.title()
    }

    fn open(&mut self) -> Option<BuiltinCommand> {
        self.status = Status::Waiting;
        Some(BuiltinCommand::Trmnl(PlayerCommand::Open))
    }

    fn close(&mut self) -> Option<BuiltinCommand> {
        Some(BuiltinCommand::Trmnl(PlayerCommand::Close))
    }

    fn input(&mut self, shortcut: Shortcut) -> BuiltinAction {
        match shortcut {
            Shortcut::Touch(Zone::Left) | Shortcut::Back => BuiltinAction::Close,
            Shortcut::Touch(Zone::Right) | Shortcut::Connectivity => BuiltinAction::OpenSettings,
            Shortcut::Select | Shortcut::Touch(Zone::Center) if self.needs_wifi() => {
                BuiltinAction::ConnectWifi
            }
            Shortcut::Select | Shortcut::Touch(Zone::Center) if self.status == Status::Setup => {
                BuiltinAction::OpenSettings
            }
            Shortcut::Select | Shortcut::Touch(Zone::Center) => {
                BuiltinAction::Command(BuiltinCommand::Trmnl(PlayerCommand::Next))
            }
            _ => BuiltinAction::None,
        }
    }

    fn handles_connectivity(&self) -> bool {
        true
    }

    fn clean_on_enter(&self) -> bool {
        true
    }

    fn report(&mut self, _report: BuiltinReport<'_>) -> bool {
        false
    }

    fn view(&self, back: &'static str) -> BuiltinView<'_> {
        BuiltinView::App(Trmnl::view(self, back))
    }
}
