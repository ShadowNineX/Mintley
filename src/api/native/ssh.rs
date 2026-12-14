//! Remote shell state is reported by the host. A cold boot always starts off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum State {
    #[default]
    Off,
    Starting,
    On,
    Stopping,
    NeedsKey,
    Failed,
}

impl State {
    pub fn token(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Starting => "starting",
            Self::On => "on",
            Self::Stopping => "stopping",
            Self::NeedsKey => "setup",
            Self::Failed => "failed",
        }
    }

    pub fn decode(line: &str) -> Option<Self> {
        let token = line.trim().strip_prefix("MINTLEY SSH_STATE ")?;
        [
            Self::Off,
            Self::Starting,
            Self::On,
            Self::Stopping,
            Self::NeedsKey,
            Self::Failed,
        ]
        .into_iter()
        .find(|state| state.token() == token)
    }
}
