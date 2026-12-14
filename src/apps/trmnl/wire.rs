use mintley_api::native::display::Rotation;
pub use mintley_api::native::trmnl::Source;

use crate::trmnl::{
    Frame, MAX_IMAGE_BYTES, PlayerCommand, PlayerUpdate, account::DeviceInfo, setup,
    special::Special,
};

pub const CHUNK_BYTES: usize = 128;
pub const PLAYLIST_DIRECTORY: &str = "/home/trmnl";

pub fn encode_command(command: PlayerCommand) -> String {
    use PlayerCommand::*;
    match command {
        Open => "^o\n".into(),
        Resume => "^resume\n".into(),
        Next => "^n\n".into(),
        Close => "^c\n".into(),
        ReadSettings => "^i\n".into(),
        PauseForSettings => "^c\n^i\n".into(),
        Interval(seconds) => format!("^interval {seconds}\n"),
        Source(source) => format!("^source {}\n", source.code()),
        Fullscreen(enabled) => format!("^fullscreen {}\n", u8::from(enabled)),
        Background(enabled) => format!("^background {}\n", u8::from(enabled)),
        Rotate(rotation) => format!("^rotate {}\n", rotation.degrees()),
        Identity => "^identity\n".into(),
        Pair => "^pair\n".into(),
        Special(action) => format!("^special {}\n", action.header().1.to_string_lossy()),
    }
}

/// Parse one serial action after removing the prefix and splitting its arguments.
pub fn decode_command(operation: &str, args: &str) -> Option<PlayerCommand> {
    Some(match (operation, args) {
        ("o", "") => PlayerCommand::Open,
        ("resume", "") => PlayerCommand::Resume,
        ("n", "") => PlayerCommand::Next,
        ("c", "") => PlayerCommand::Close,
        ("i", "") => PlayerCommand::ReadSettings,
        ("interval", seconds) => PlayerCommand::Interval(seconds.parse().ok()?),
        ("source", mode) => PlayerCommand::Source(Source::parse(mode)?),
        ("fullscreen", "1") => PlayerCommand::Fullscreen(true),
        ("fullscreen", "0") => PlayerCommand::Fullscreen(false),
        ("background", "1") => PlayerCommand::Background(true),
        ("background", "0") => PlayerCommand::Background(false),
        ("rotate", value) => PlayerCommand::Rotate(Rotation::from_degrees(value.parse().ok()?)?),
        ("identity", "") => PlayerCommand::Identity,
        ("pair", "") => PlayerCommand::Pair,
        ("special", name) => PlayerCommand::Special(Special::parse(name)?),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountStatus {
    #[default]
    Loading,
    Setup,
    Ready,
    Saved,
    Offline,
    Restricted,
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
            Self::Restricted => "restricted",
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

struct Incoming {
    length: usize,
    bytes: Vec<u8>,
}

/// Read application updates from one TRMNL serial stream.
#[derive(Default)]
pub struct Reader {
    incoming: Option<Incoming>,
    source: Source,
}

impl Reader {
    /// Return a complete update. Image fragments and unrecognized lines return `None`.
    pub fn feed(&mut self, line: &str) -> Option<PlayerUpdate> {
        match Packet::decode(line)? {
            Packet::InvalidImage => {
                self.incoming = None;
                None
            }
            Packet::Image(length) => {
                let mut bytes = Vec::new();
                self.incoming = bytes
                    .try_reserve_exact(length)
                    .ok()
                    .map(|()| Incoming { length, bytes });
                None
            }
            Packet::Data(chunk) => {
                if let Some(incoming) = &mut self.incoming {
                    if chunk.len() <= incoming.length - incoming.bytes.len() {
                        incoming.bytes.extend_from_slice(&chunk);
                    } else {
                        self.incoming = None;
                    }
                }
                None
            }
            Packet::End => Some(
                self.incoming
                    .take()
                    .filter(|data| data.bytes.len() == data.length)
                    .and_then(|data| Frame::decode(&data.bytes).ok())
                    .map_or(PlayerUpdate::State(Status::Invalid), PlayerUpdate::Frame),
            ),
            Packet::Update(update) => {
                if let PlayerUpdate::Preferences { source, .. } = update
                    && self.source != source
                {
                    self.source = source;
                    self.incoming = None;
                }
                Some(update)
            }
        }
    }
}

enum Packet {
    Update(PlayerUpdate),
    InvalidImage,
    Image(usize),
    Data(Vec<u8>),
    End,
}

impl Packet {
    fn decode(line: &str) -> Option<Self> {
        let body = line.trim().strip_prefix("MINTLEY TRMNL ")?;
        if body == "END" {
            return Some(Self::End);
        }
        let (kind, value) = body.split_once(' ').unwrap_or((body, ""));
        let update = match kind {
            "STATE" => PlayerUpdate::State(match value {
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
            }),
            "BACKGROUND" => PlayerUpdate::Background(match value {
                "0" => false,
                "1" => true,
                _ => return None,
            }),
            "IMAGE-ROTATION" => {
                PlayerUpdate::ImageRotation(Rotation::from_degrees(value.parse().ok()?)?)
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
                PlayerUpdate::Pairing {
                    state,
                    mac,
                    friendly_id,
                }
            }
            "ACCOUNT" => PlayerUpdate::Account(match value {
                "loading" => AccountStatus::Loading,
                "setup" => AccountStatus::Setup,
                "ready" => AccountStatus::Ready,
                "saved" => AccountStatus::Saved,
                "offline" => AccountStatus::Offline,
                "restricted" => AccountStatus::Restricted,
                "failed" => AccountStatus::Failed,
                _ => return None,
            }),
            "DEVICE" if value.len() <= 4096 => {
                PlayerUpdate::Device(DeviceInfo::from_report(value)?)
            }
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
                PlayerUpdate::Preferences {
                    source,
                    seconds,
                    fullscreen,
                }
            }
            "IMAGE" => {
                let count = value
                    .parse()
                    .ok()
                    .filter(|n| (1..=MAX_IMAGE_BYTES).contains(n));
                return Some(count.map_or(Self::InvalidImage, Self::Image));
            }
            "DATA" => return Some(Self::data(value).map_or(Self::InvalidImage, Self::Data)),
            _ => return None,
        };
        Some(Self::Update(update))
    }

    fn data(value: &str) -> Option<Vec<u8>> {
        if value.is_empty() || !value.len().is_multiple_of(2) || value.len() > 2 * CHUNK_BYTES {
            return None;
        }
        value
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| {
                let high = char::from(pair[0]).to_digit(16)? as u8;
                let low = char::from(pair[1]).to_digit(16)? as u8;
                Some((high << 4) | low)
            })
            .collect()
    }
}
