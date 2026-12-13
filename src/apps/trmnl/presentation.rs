mod settings;
use settings::SettingsPage;

use crate::apps::trmnl::{
    Frame,
    account::DeviceInfo,
    special::Special,
    wire::{AccountStatus, CLOSE, NEXT, OPEN, Pairing, Report, Source, Status},
};
use crate::ui::AppView;

use crate::os::{display::Rotation, navigation::NavigationInput as Shortcut};

struct Incoming {
    length: usize,
    bytes: Vec<u8>,
}

pub enum Navigation {
    None,
    Back,
    Settings,
    ConnectWifi,
    Special(Special),
    Command(String),
}

#[derive(Default)]
pub struct Trmnl {
    frame: Option<Frame>,
    incoming: Option<Incoming>,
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
    pub fn set_frame(&mut self, frame: Frame) {
        self.frame = Some(frame);
    }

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

    pub fn update(&mut self, report: Report) -> bool {
        match report {
            Report::State(status) => {
                if self.status == status {
                    return false;
                }
                self.status = status;
            }
            Report::Image(length) => {
                let mut bytes = Vec::new();
                self.incoming = bytes
                    .try_reserve_exact(length)
                    .ok()
                    .map(|()| Incoming { length, bytes });
                return false;
            }
            Report::Data(chunk) => {
                if let Some(incoming) = &mut self.incoming {
                    if incoming.bytes.len() + chunk.len() <= incoming.length {
                        incoming.bytes.extend_from_slice(&chunk);
                    } else {
                        self.incoming = None;
                    }
                }
                return false;
            }
            Report::End => {
                let frame = self
                    .incoming
                    .take()
                    .filter(|data| data.bytes.len() == data.length)
                    .and_then(|data| Frame::decode(&data.bytes).ok());
                if let Some(frame) = frame {
                    self.set_frame(frame);
                } else {
                    self.status = Status::Invalid;
                }
            }
            Report::Account(status) => self.account = status,
            Report::Background(enabled) => self.background = enabled,
            Report::ImageRotation(rotation) => self.rotation = rotation,
            Report::Pairing {
                state,
                mac,
                friendly_id,
            } => {
                if self.page == SettingsPage::Pairing
                    && self.mac.is_none()
                    && mac.is_some()
                    && state == Pairing::Ready
                {
                    self.focus = 1;
                }
                self.pairing = state;
                self.mac = mac;
                self.friendly_id = friendly_id;
            }
            Report::Device(device) => self.device = Some(device),
            Report::Preferences {
                source,
                seconds,
                fullscreen,
            } => {
                if self.source != source {
                    self.frame = None;
                    self.incoming = None;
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

    pub fn open(&mut self) -> &'static str {
        self.status = Status::Waiting;
        OPEN
    }

    pub fn player_input(&self, shortcut: Shortcut) -> Navigation {
        use crate::os::touch::Zone;
        match shortcut {
            Shortcut::Touch(Zone::Left) | Shortcut::Back => Navigation::Back,
            Shortcut::Touch(Zone::Right) | Shortcut::Connectivity => Navigation::Settings,
            Shortcut::Select | Shortcut::Touch(Zone::Center) if self.needs_wifi() => {
                Navigation::ConnectWifi
            }
            Shortcut::Select | Shortcut::Touch(Zone::Center) if self.status == Status::Setup => {
                Navigation::Settings
            }
            Shortcut::Select | Shortcut::Touch(Zone::Center) => Navigation::Command(NEXT.into()),
            _ => Navigation::None,
        }
    }

    pub fn close(&mut self) -> &'static str {
        CLOSE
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
