//! Explicit, one-shot actions for the TRMNL Cloud display endpoint.
use std::ffi::CStr;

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

    pub fn command(self) -> String {
        format!("^special {}\n", self.header().1.to_string_lossy())
    }

    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|action| action.header().1.to_bytes() == name.as_bytes())
    }
}
