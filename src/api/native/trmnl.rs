//! Commands and options shared by the TRMNL presentation and its player.

use core::ffi::CStr;

use super::display::Rotation;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlayerCommand {
    Open,
    Resume,
    Next,
    Close,
    ReadSettings,
    PauseForSettings,
    Interval(u32),
    Source(Source),
    Fullscreen(bool),
    Background(bool),
    Rotate(Rotation),
    Identity,
    Pair,
    Special(Special),
}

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

/// A one-shot TRMNL Cloud display action.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Special {
    Identify,
    RestartPlaylist,
    GuestMode,
    SendToMe,
}

impl Special {
    pub const ALL: [Self; 4] = [
        Self::Identify,
        Self::RestartPlaylist,
        Self::GuestMode,
        Self::SendToMe,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Identify => "Identify",
            Self::RestartPlaylist => "Restart playlist",
            Self::GuestMode => "Guest mode",
            Self::SendToMe => "Send to me",
        }
    }

    pub fn header(self) -> (&'static CStr, &'static CStr) {
        (
            c"special_function",
            match self {
                Self::Identify => c"identify",
                Self::RestartPlaylist => c"restart_playlist",
                Self::GuestMode => c"guest_mode",
                Self::SendToMe => c"send_to_me",
            },
        )
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.header().1.to_bytes() == name.as_bytes())
    }
}
