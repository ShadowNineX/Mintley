use core::{
    fmt::{self, Display},
    num::NonZeroU64,
};

pub const MAX_MODULE_BYTES: usize = 16 * 1024;
pub const LOAD_CHUNK_BYTES: usize = 64;
pub const GUEST_LAUNCH_V1: &str = "MINTLEY GUEST_LAUNCH 1";

use mintley_api::native::apps::MAX_APP_ID_BYTES;
pub use mintley_api::native::apps::{AppId, UserAppId};

/// Identifies one opening of a guest within a shell session.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GuestLaunch {
    pub id: UserAppId,
    sequence: NonZeroU64,
}

impl GuestLaunch {
    pub fn new(id: UserAppId, sequence: u64) -> Option<Self> {
        Some(Self {
            id,
            sequence: NonZeroU64::new(sequence)?,
        })
    }

    pub fn parse(token: &str) -> Option<Self> {
        let (id, sequence) = token.split_once(' ')?;
        Self::parse_fields(id, sequence)
    }

    fn parse_fields(id: &str, sequence: &str) -> Option<Self> {
        if !sequence.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Self::new(UserAppId::parse(id)?, sequence.parse().ok()?)
    }
}

impl Display for GuestLaunch {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{} {}", self.id.as_str(), self.sequence)
    }
}

/// Unwraps the guest identifier and its serial payload.
pub fn decode_guest_record(line: &str) -> Option<(GuestLaunch, &str)> {
    let mut fields = line
        .trim_end_matches(['\r', '\n'])
        .strip_prefix("MINTLEY GUEST ")?
        .splitn(3, ' ');
    let launch = GuestLaunch::parse_fields(fields.next()?, fields.next()?)?;
    Some((launch, fields.next()?))
}

/// Persist a stable app ID. The Home marker cannot collide with an app name.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
pub struct Startup(pub Option<AppId>);

impl Startup {
    pub fn parse(token: &str) -> Option<Self> {
        if token == "-" {
            Some(Self(None))
        } else {
            AppId::parse(token).map(|id| Self(Some(id)))
        }
    }

    pub fn token(&self) -> &str {
        self.0.as_ref().map_or("-", AppId::id)
    }
}

impl crate::preferences::Record for Startup {
    const MAX_BYTES: usize = 1 + MAX_APP_ID_BYTES;
    fn encode(&self, out: &mut Vec<u8>) {
        out.push(1);
        out.extend_from_slice(self.token().as_bytes());
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        let [1, payload @ ..] = bytes else {
            return None;
        };
        Self::parse(core::str::from_utf8(payload).ok()?)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command<'a> {
    Begin(UserAppId, usize),
    Data(&'a str),
    Commit,
    Cancel,
    Run(UserAppId),
    Launch(GuestLaunch),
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
        ("launch", owner) => Some(Command::Launch(GuestLaunch::parse(owner)?)),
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
    Capacity,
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
            Self::Capacity => "capacity",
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
            "capacity" => Some(Self::Capacity),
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
            Self::Capacity => "Too many apps are waiting for requests",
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

/// Feedback from a guest turn, carried separately from package management.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GuestReport {
    Running,
    Result(i32),
    Fault(Failure),
    Rejected(Failure),
    Closed,
}

impl GuestReport {
    pub fn from_report(report: Report) -> Option<Self> {
        Some(match report {
            Report::Running => Self::Running,
            Report::Result(value) => Self::Result(value),
            Report::Fault(failure) => Self::Fault(failure),
            Report::Rejected(failure) => Self::Rejected(failure),
            Report::Closed => Self::Closed,
            _ => return None,
        })
    }
}

impl From<GuestReport> for Report {
    fn from(report: GuestReport) -> Self {
        match report {
            GuestReport::Running => Self::Running,
            GuestReport::Result(value) => Self::Result(value),
            GuestReport::Fault(failure) => Self::Fault(failure),
            GuestReport::Rejected(failure) => Self::Rejected(failure),
            GuestReport::Closed => Self::Closed,
        }
    }
}

impl Display for GuestReport {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        Display::fmt(&Report::from(*self), out)
    }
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
#[path = "../../tests/os/core/apps.rs"]
mod tests;
