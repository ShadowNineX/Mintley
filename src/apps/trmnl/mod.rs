pub mod account;
pub mod check_in;
mod frame;
pub mod setup;
pub mod special;
pub mod wire;

use mintley_api::native::display::Rotation;
use serde_json::Value;
use special::Special;
use wire::{AccountStatus, Pairing, Source, Status};

pub use frame::Frame;
pub use mintley_api::native::trmnl::PlayerCommand;

/// Results the player sends to its presentation. Decoded frames transfer ownership.
pub enum PlayerUpdate {
    State(Status),
    Frame(Frame),
    Background(bool),
    ImageRotation(Rotation),
    Pairing {
        state: Pairing,
        mac: Option<String>,
        friendly_id: Option<String>,
    },
    Account(AccountStatus),
    Device(account::DeviceInfo),
    Preferences {
        source: Source,
        seconds: u32,
        fullscreen: bool,
    },
}

pub const DISPLAY_URL: &str = "https://trmnl.com/api/display";
pub const CURRENT_DISPLAY_URL: &str = "https://trmnl.com/api/display/current";
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024;
pub const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_REFRESH_SECONDS: u32 = 1800;
const RETRY_MS: u64 = 60_000;

#[derive(Debug, Eq, PartialEq)]
pub struct Display {
    pub action: Option<Special>,
    pub image_url: Option<String>,
    pub refresh_seconds: u32,
}

#[derive(Debug, Eq, PartialEq)]
pub enum DisplayError {
    Unlinked,
    Invalid,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CloudRequest {
    Current,
    Advance,
}

impl Display {
    pub fn parse(response: &[u8]) -> Result<Self, DisplayError> {
        Self::parse_for(response, Source::Cloud, None)
    }

    pub fn parse_for(
        response: &[u8],
        source: Source,
        requested: Option<Special>,
    ) -> Result<Self, DisplayError> {
        let value: Value = serde_json::from_slice(response).map_err(|_| DisplayError::Invalid)?;
        Self::parse_value(&value, source, requested)
    }

    /// An empty playlist history lets a newly paired player request its first slide.
    pub fn parse_current(response: &[u8]) -> Result<Option<Self>, DisplayError> {
        let value: Value = serde_json::from_slice(response).map_err(|_| DisplayError::Invalid)?;
        if number(&value["status"]) == Some(404) {
            return Ok(None);
        }
        let display = Self::parse_value(&value, Source::Cloud, None)?;
        if display.image_url.is_none() || display.action.is_some() {
            return Err(DisplayError::Invalid);
        }
        Ok(Some(display))
    }

    fn parse_value(
        value: &Value,
        source: Source,
        requested: Option<Special>,
    ) -> Result<Self, DisplayError> {
        if source != Source::Cloud && requested.is_some() {
            return Err(DisplayError::Invalid);
        }
        match number(&value["status"]) {
            Some(202) => return Err(DisplayError::Unlinked),
            Some(0 | 200) | None => {}
            _ => return Err(DisplayError::Invalid),
        }
        let refresh_seconds = number(&value["refresh_rate"]).filter(|&seconds| seconds > 0);
        // "special_function" is the website's button preference. Only "action"
        // describes this reply. A missing guest screen falls back to Identify.
        let action = value["action"].as_str().and_then(Special::parse);
        if let Some(expected) = requested
            && action != Some(expected)
            && !(expected == Special::GuestMode && action == Some(Special::Identify))
        {
            return Err(DisplayError::Invalid);
        }
        let action = match (source, requested, action) {
            (Source::Cloud, _, Some(Special::Identify)) => Some(Special::Identify),
            _ => requested,
        };
        let allow_empty = matches!(action, Some(Special::Identify | Special::SendToMe))
            || (requested.is_none() && refresh_seconds.is_some());
        let image_url = match &value["image_url"] {
            Value::Null if allow_empty => None,
            Value::String(url) if url.is_empty() && allow_empty => None,
            Value::String(url)
                if url.len() <= 4096
                    && (url.starts_with("https://")
                        || source == Source::Custom && url.starts_with("http://")) =>
            {
                Some(url.clone())
            }
            _ => return Err(DisplayError::Invalid),
        };
        Ok(Self {
            action,
            image_url,
            refresh_seconds: refresh_seconds.unwrap_or(DEFAULT_REFRESH_SECONDS),
        })
    }
}

fn number(value: &Value) -> Option<u32> {
    match value {
        Value::String(number) => number.parse().ok(),
        Value::Number(number) => u32::try_from(number.as_u64()?).ok(),
        _ => None,
    }
}

#[derive(Default)]
pub struct Schedule {
    advance_at_ms: u64,
    sync_at_ms: Option<u64>,
    last_check_ms: Option<u64>,
}

impl Schedule {
    pub fn restore(&mut self, next_ms: u64) {
        *self = Self {
            advance_at_ms: next_ms,
            ..Self::default()
        };
    }

    pub fn restore_cloud(&mut self, next_ms: u64) {
        self.restore(next_ms);
        self.sync_at_ms = Some(0);
    }

    /// Reconcile on entry, preserving any pending retry and limiting quick reopens.
    pub fn sync_on_entry(&mut self, now_ms: u64) {
        if self.sync_at_ms.is_none()
            && self
                .last_check_ms
                .is_none_or(|last| now_ms < last || now_ms - last >= 30_000)
        {
            self.sync_at_ms = Some(0);
        }
    }

    pub fn cloud_request(&self) -> CloudRequest {
        match self.sync_at_ms {
            Some(_) => CloudRequest::Current,
            None => CloudRequest::Advance,
        }
    }

    pub fn deadline_ms(&self) -> u64 {
        self.sync_at_ms.unwrap_or(self.advance_at_ms)
    }

    pub fn is_due(&self, now_ms: u64) -> bool {
        now_ms >= self.deadline_ms()
    }

    pub fn wait_ms(&self, now_ms: u64) -> u64 {
        self.deadline_ms().saturating_sub(now_ms)
    }

    pub fn updated(&mut self, now_ms: u64, refresh_seconds: u32) -> u64 {
        self.advance_at_ms = now_ms.saturating_add(u64::from(refresh_seconds) * 1000);
        self.finish_check(now_ms)
    }

    pub fn synchronized(&mut self, now_ms: u64, refresh_seconds: u32, same_screen: bool) -> u64 {
        if same_screen && self.advance_at_ms > now_ms {
            self.finish_check(now_ms)
        } else {
            self.updated(now_ms, refresh_seconds)
        }
    }

    fn finish_check(&mut self, now_ms: u64) -> u64 {
        self.sync_at_ms = None;
        self.last_check_ms = Some(now_ms);
        self.advance_at_ms
    }

    pub fn retry(&mut self, now_ms: u64, source: Source) {
        self.last_check_ms = Some(now_ms);
        let retry_at_ms = now_ms.saturating_add(RETRY_MS);
        if source == Source::Cloud {
            // TRMNL may have selected a new slide even if the request or download failed.
            self.sync_at_ms = Some(retry_at_ms);
        } else {
            self.advance_at_ms = retry_at_ms;
        }
    }

    pub fn resume_retry(&mut self) {
        if let Some(sync_at_ms) = &mut self.sync_at_ms {
            *sync_at_ms = 0;
        } else {
            self.advance_at_ms = 0;
        }
    }
}

#[cfg(feature = "ui")]
pub mod presentation;
#[cfg(test)]
#[path = "../../../tests/apps/trmnl/lib.rs"]
mod tests;
