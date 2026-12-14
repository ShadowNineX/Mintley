pub const MAX_APP_ID_BYTES: usize = 20;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct UserAppId {
    bytes: [u8; MAX_APP_ID_BYTES],
    len: u8,
}

impl UserAppId {
    pub fn parse(id: &str) -> Option<Self> {
        if !(1..=MAX_APP_ID_BYTES).contains(&id.len())
            || AppId::system(id).is_some()
            || id.starts_with('-')
            || id.ends_with('-')
            || !id
                .bytes()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == b'-')
        {
            return None;
        }
        let mut bytes = [0; MAX_APP_ID_BYTES];
        bytes[..id.len()].copy_from_slice(id.as_bytes());
        Some(Self {
            bytes,
            len: id.len() as u8,
        })
    }

    pub fn as_str(&self) -> &str {
        core::str::from_utf8(&self.bytes[..usize::from(self.len)]).unwrap()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppId {
    FocusTimer,
    Settings,
    Trmnl,
    Clock,
    User(UserAppId),
}

impl AppId {
    pub const SYSTEM: [Self; 4] = [Self::FocusTimer, Self::Settings, Self::Trmnl, Self::Clock];

    fn system(id: &str) -> Option<Self> {
        Self::SYSTEM.into_iter().find(|app| app.id() == id)
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::system(id).or_else(|| UserAppId::parse(id).map(Self::User))
    }

    pub fn id(&self) -> &str {
        match self {
            Self::FocusTimer => "focus",
            Self::Settings => "settings",
            Self::Trmnl => "trmnl",
            Self::Clock => "clock",
            Self::User(id) => id.as_str(),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::FocusTimer => "Focus timer",
            Self::Settings => "Settings",
            Self::Trmnl => "TRMNL",
            Self::Clock => "Clock",
            Self::User(id) => id.as_str(),
        }
    }

    pub const fn is_system(self) -> bool {
        !matches!(self, Self::User(_))
    }

    pub const fn settings_title(self) -> Option<&'static str> {
        match self {
            Self::Trmnl => Some("TRMNL"),
            _ => None,
        }
    }
}
