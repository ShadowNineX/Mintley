use core::fmt::{self, Display};

pub const MAX_MODULE_BYTES: usize = 16 * 1024;
pub const LOAD_CHUNK_BYTES: usize = 64;
const MAX_APP_ID_BYTES: usize = 20;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct UserAppId {
    bytes: [u8; MAX_APP_ID_BYTES],
    len: u8,
}

impl UserAppId {
    pub fn parse(id: &str) -> Option<Self> {
        if !(1..=MAX_APP_ID_BYTES).contains(&id.len())
            || matches!(id, "focus" | "settings" | "trmnl")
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
    User(UserAppId),
}

impl AppId {
    pub const SYSTEM: [Self; 3] = [Self::FocusTimer, Self::Settings, Self::Trmnl];

    pub fn parse(id: &str) -> Option<Self> {
        Some(match id {
            "focus" => Self::FocusTimer,
            "settings" => Self::Settings,
            "trmnl" => Self::Trmnl,
            id => Self::User(UserAppId::parse(id)?),
        })
    }

    pub fn id(&self) -> &str {
        match self {
            Self::FocusTimer => "focus",
            Self::Settings => "settings",
            Self::Trmnl => "trmnl",
            Self::User(id) => id.as_str(),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Self::FocusTimer => "Focus timer",
            Self::Settings => "Settings",
            Self::Trmnl => "TRMNL",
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command<'a> {
    Begin(UserAppId, usize),
    Data(&'a str),
    Commit,
    Cancel,
    Run(UserAppId),
    Close,
    Catalog,
    Uninstall(AppId),
}

pub fn decode_command(line: &str) -> Option<Command<'_>> {
    let (command, argument) = line.split_once(' ').unwrap_or((line, ""));
    match (command, argument) {
        ("begin", argument) => {
            let (id, size) = argument.split_once(' ')?;
            Some(Command::Begin(UserAppId::parse(id)?, size.parse().ok()?))
        }
        ("data", data) => Some(Command::Data(data)),
        ("commit", "") => Some(Command::Commit),
        ("cancel", "") => Some(Command::Cancel),
        ("run", id) => Some(Command::Run(UserAppId::parse(id)?)),
        ("close", "") => Some(Command::Close),
        ("catalog", "") => Some(Command::Catalog),
        ("uninstall", id) => Some(Command::Uninstall(AppId::parse(id)?)),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Invalid,
    Trap,
    Budget,
    Memory,
    Unavailable,
    Storage,
    Transfer,
    Protected,
    StorageFull,
    Download,
}

impl Failure {
    fn token(self) -> &'static str {
        match self {
            Self::Invalid => "invalid",
            Self::Trap => "trap",
            Self::Budget => "budget",
            Self::Memory => "memory",
            Self::Unavailable => "unavailable",
            Self::Storage => "storage",
            Self::Transfer => "transfer",
            Self::Protected => "protected",
            Self::StorageFull => "storage-full",
            Self::Download => "download",
        }
    }

    fn from_token(token: &str) -> Option<Self> {
        match token {
            "invalid" => Some(Self::Invalid),
            "trap" => Some(Self::Trap),
            "budget" => Some(Self::Budget),
            "memory" => Some(Self::Memory),
            "unavailable" => Some(Self::Unavailable),
            "storage" => Some(Self::Storage),
            "transfer" => Some(Self::Transfer),
            "protected" => Some(Self::Protected),
            "storage-full" => Some(Self::StorageFull),
            "download" => Some(Self::Download),
            _ => None,
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::Invalid => "Invalid or unsupported app",
            Self::Trap => "The app stopped after a fault",
            Self::Budget => "The app exceeded its execution limit",
            Self::Memory => "The app exceeded its memory limit",
            Self::Unavailable => "App runtime unavailable",
            Self::Storage => "Could not access app storage",
            Self::Transfer => "App transfer incomplete or invalid",
            Self::Protected => "System apps cannot be removed",
            Self::StorageFull => "Storage is full. Free space to install an app.",
            Self::Download => "Could not download the app package",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Report {
    CatalogStart(usize),
    CatalogEntry(UserAppId),
    CatalogEnd,
    Received(usize),
    Canceled,
    Closed,
    Installed,
    Removed,
    Running,
    Result(i32),
    Fault(Failure),
    Rejected(Failure),
}

impl Display for Report {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("MINTLEY APP ")?;
        match *self {
            Self::CatalogStart(count) => write!(out, "CATALOG {count}"),
            Self::CatalogEntry(id) => write!(out, "ENTRY {}", id.as_str()),
            Self::CatalogEnd => out.write_str("END"),
            Self::Received(bytes) => write!(out, "RECEIVED {bytes}"),
            Self::Canceled => out.write_str("CANCELED"),
            Self::Closed => out.write_str("CLOSED"),
            Self::Installed => out.write_str("INSTALLED"),
            Self::Removed => out.write_str("REMOVED"),
            Self::Running => out.write_str("RUNNING"),
            Self::Result(value) => write!(out, "RESULT {value}"),
            Self::Fault(reason) => write!(out, "FAULT {}", reason.token()),
            Self::Rejected(reason) => write!(out, "REJECTED {}", reason.token()),
        }
    }
}

pub fn decode_report(line: &str) -> Option<Report> {
    let line = line.trim().strip_prefix("MINTLEY APP ")?;
    let (report, argument) = line.split_once(' ').unwrap_or((line, ""));
    match (report, argument) {
        ("CATALOG", count) => Some(Report::CatalogStart(count.parse().ok()?)),
        ("ENTRY", id) => Some(Report::CatalogEntry(UserAppId::parse(id)?)),
        ("END", "") => Some(Report::CatalogEnd),
        ("RECEIVED", bytes) => Some(Report::Received(bytes.parse().ok()?)),
        ("CANCELED", "") => Some(Report::Canceled),
        ("CLOSED", "") => Some(Report::Closed),
        ("INSTALLED", "") => Some(Report::Installed),
        ("REMOVED", "") => Some(Report::Removed),
        ("RUNNING", "") => Some(Report::Running),
        ("RESULT", value) => Some(Report::Result(value.parse().ok()?)),
        ("FAULT", reason) => Some(Report::Fault(Failure::from_token(reason)?)),
        ("REJECTED", reason) => Some(Report::Rejected(Failure::from_token(reason)?)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_entries_keep_their_system_identity() {
        assert!(AppId::SYSTEM.iter().all(|app| app.is_system()));
        assert!(!AppId::parse("clock").unwrap().is_system());
        assert_eq!(
            decode_command("uninstall settings"),
            Some(Command::Uninstall(AppId::Settings))
        );
        assert_eq!(
            decode_report("MINTLEY APP REJECTED protected"),
            Some(Report::Rejected(Failure::Protected))
        );
    }

    #[test]
    fn app_commands_and_catalog_require_valid_ids() {
        let notes = UserAppId::parse("notes").unwrap();
        assert_eq!(decode_command("begin 64"), None);
        assert_eq!(decode_command("run"), None);
        assert_eq!(
            decode_command("begin notes 64"),
            Some(Command::Begin(notes, 64))
        );
        assert_eq!(decode_command("run notes"), Some(Command::Run(notes)));
        for unsafe_id in ["../notes", ".", "a/b", "settings", "Notes", "notes-"] {
            assert!(UserAppId::parse(unsafe_id).is_none());
        }
        assert_eq!(
            decode_report("MINTLEY APP CATALOG 12"),
            Some(Report::CatalogStart(12))
        );
        assert_eq!(
            decode_report("MINTLEY APP ENTRY notes"),
            Some(Report::CatalogEntry(notes))
        );
        assert_eq!(decode_report("MINTLEY APP END"), Some(Report::CatalogEnd));
        assert_eq!(decode_report("MINTLEY APP ENTRY settings"), None);
    }
}
