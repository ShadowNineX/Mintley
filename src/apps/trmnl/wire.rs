use crate::os::display::Rotation;

use crate::apps::trmnl::{MAX_IMAGE_BYTES, account::DeviceInfo, setup};

pub const CHUNK_BYTES: usize = 128;
pub const OPEN: &str = "^o\n";
pub const RESUME: &str = "^resume\n";
pub const NEXT: &str = "^n\n";
pub const CLOSE: &str = "^c\n";
pub const READ_SETTINGS: &str = "^i\n";
pub const PLAYLIST_DIRECTORY: &str = "/home/trmnl";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    #[default]
    Local,
    Cloud,
    Custom,
}

impl Source {
    pub const ALL: [Self; 3] = [Self::Local, Self::Cloud, Self::Custom];

    pub const fn requires_wifi(self) -> bool {
        !matches!(self, Self::Local)
    }

    pub const fn code(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Cloud => "cloud",
            Self::Custom => "custom",
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Local => "Local playlist",
            Self::Cloud => "TRMNL Cloud",
            Self::Custom => "Custom server",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|source| source.code() == value)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountStatus {
    #[default]
    Loading,
    Setup,
    Ready,
    Saved,
    Offline,
    Failed,
}

impl AccountStatus {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Loading => "loading",
            Self::Setup => "setup",
            Self::Ready => "ready",
            Self::Saved => "saved",
            Self::Offline => "offline",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Waiting,
    Setup,
    Syncing,
    Identified,
    SendRequested,
    ActionFailed,
    Current,
    Holding,
    Empty,
    Unlinked,
    Offline,
    Invalid,
}

impl Status {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Setup => "setup",
            Self::Syncing => "syncing",
            Self::Identified => "identified",
            Self::SendRequested => "send-requested",
            Self::ActionFailed => "action-failed",
            Self::Current => "current",
            Self::Holding => "holding",
            Self::Empty => "empty",
            Self::Unlinked => "unlinked",
            Self::Offline => "offline",
            Self::Invalid => "invalid",
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting for the device…",
            Self::Setup => "Configure this source before starting TRMNL.",
            Self::Syncing => "Fetching your playlist…",
            Self::Identified => "TRMNL Friendly ID",
            Self::SendRequested => "TRMNL accepted your email request.",
            Self::ActionFailed => "Couldn’t confirm the request. Check TRMNL before trying again.",
            Self::Current => "",
            Self::Holding => "Waiting for the next scheduled screen…",
            Self::Empty => "Add PNG or BMP screens to /home/trmnl.",
            Self::Unlinked => "Link this device in your TRMNL account.",
            Self::Offline => "Can’t reach the server. Select Retry to try again.",
            Self::Invalid => "TRMNL couldn’t load this screen. Select Retry to try again.",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pairing {
    #[default]
    Ready,
    Connecting,
    UnknownDevice,
    Linked,
    Offline,
    Unavailable,
}

impl Pairing {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::Connecting => "connecting",
            Self::UnknownDevice => "unregistered",
            Self::Linked => "linked",
            Self::Offline => "offline",
            Self::Unavailable => "unavailable",
        }
    }

    fn parse(value: &str) -> Option<Self> {
        [
            Self::Ready,
            Self::Connecting,
            Self::UnknownDevice,
            Self::Linked,
            Self::Offline,
            Self::Unavailable,
        ]
        .into_iter()
        .find(|state| state.code() == value)
    }
}

pub enum Report {
    State(Status),
    Image(usize),
    Data(Vec<u8>),
    End,
    Background(bool),
    ImageRotation(Rotation),
    Pairing {
        state: Pairing,
        mac: Option<String>,
        friendly_id: Option<String>,
    },
    Account(AccountStatus),
    Device(DeviceInfo),
    Preferences {
        source: Source,
        seconds: u32,
        fullscreen: bool,
    },
}

impl Report {
    pub fn decode(line: &str) -> Option<Self> {
        let body = line.trim().strip_prefix("MINTLEY TRMNL ")?;
        if body == "END" {
            return Some(Self::End);
        }
        let (kind, value) = body.split_once(' ')?;
        match kind {
            "STATE" => Some(Self::State(match value {
                "waiting" => Status::Waiting,
                "setup" => Status::Setup,
                "syncing" => Status::Syncing,
                "identified" => Status::Identified,
                "send-requested" => Status::SendRequested,
                "action-failed" => Status::ActionFailed,
                "current" => Status::Current,
                "holding" => Status::Holding,
                "empty" => Status::Empty,
                "unlinked" => Status::Unlinked,
                "offline" => Status::Offline,
                "invalid" => Status::Invalid,
                _ => return None,
            })),
            "BACKGROUND" => match value {
                "0" => Some(Self::Background(false)),
                "1" => Some(Self::Background(true)),
                _ => None,
            },
            "IMAGE-ROTATION" => {
                Rotation::from_degrees(value.parse().ok()?).map(Self::ImageRotation)
            }
            "PAIRING" => {
                let mut fields = value.split_ascii_whitespace();
                let state = Pairing::parse(fields.next()?)?;
                let mac = fields
                    .next()
                    .filter(|mac| {
                        mac.len() == 17
                            && mac
                                .bytes()
                                .all(|byte| byte.is_ascii_hexdigit() || byte == b':')
                    })
                    .map(str::to_owned);
                let friendly_id = fields
                    .next()
                    .and_then(setup::friendly_id)
                    .map(str::to_owned);
                Some(Self::Pairing {
                    state,
                    mac,
                    friendly_id,
                })
            }
            "ACCOUNT" => Some(Self::Account(match value {
                "loading" => AccountStatus::Loading,
                "setup" => AccountStatus::Setup,
                "ready" => AccountStatus::Ready,
                "saved" => AccountStatus::Saved,
                "offline" => AccountStatus::Offline,
                "failed" => AccountStatus::Failed,
                _ => return None,
            })),
            "DEVICE" if value.len() <= 4096 => Some(Self::Device(DeviceInfo::from_report(value)?)),
            "PREFERENCES" => {
                let mut fields = value.split_ascii_whitespace();
                let source = Source::parse(fields.next()?)?;
                let seconds = fields
                    .next()?
                    .parse()
                    .ok()
                    .filter(|n| (300..=86400).contains(n))?;
                let fullscreen = match fields.next()? {
                    "1" => true,
                    "0" => false,
                    _ => return None,
                };
                Some(Self::Preferences {
                    source,
                    seconds,
                    fullscreen,
                })
            }
            "IMAGE" => {
                let count = value
                    .parse()
                    .ok()
                    .filter(|n| (1..=MAX_IMAGE_BYTES).contains(n))?;
                Some(Self::Image(count))
            }
            "DATA"
                if !value.is_empty() && value.len() % 2 == 0 && value.len() <= 2 * CHUNK_BYTES =>
            {
                let bytes = value
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| {
                        let high = char::from(pair[0]).to_digit(16)? as u8;
                        let low = char::from(pair[1]).to_digit(16)? as u8;
                        Some((high << 4) | low)
                    })
                    .collect::<Option<Vec<_>>>()?;
                Some(Self::Data(bytes))
            }
            _ => None,
        }
    }
}
