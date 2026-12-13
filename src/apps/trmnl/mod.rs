pub mod account;
pub mod cache;
pub mod check_in;
mod frame;
pub mod setup;
pub mod special;
pub mod wire;

use serde_json::Value;
use special::Special;
use wire::Source;

pub use frame::Frame;

pub const DISPLAY_URL: &str = "https://trmnl.com/api/display";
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

impl Display {
    pub fn parse(response: &[u8]) -> Result<Self, DisplayError> {
        Self::parse_for(response, Source::Cloud, None)
    }

    pub fn parse_for(
        response: &[u8],
        source: Source,
        requested: Option<Special>,
    ) -> Result<Self, DisplayError> {
        if source != Source::Cloud && requested.is_some() {
            return Err(DisplayError::Invalid);
        }
        let value: Value = serde_json::from_slice(response).map_err(|_| DisplayError::Invalid)?;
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
    next_ms: u64,
    last_check_ms: Option<u64>,
}

impl Schedule {
    pub fn restore(&mut self, next_ms: u64) {
        self.next_ms = next_ms;
        self.last_check_ms = None;
    }

    /// A deliberate launch checks the Cloud once, even with a persisted slide.
    /// Rapidly returning to the app must not skip through the server queue.
    pub fn launch_cloud(&mut self, now_ms: u64) {
        if self
            .last_check_ms
            .is_none_or(|last| now_ms < last || now_ms - last >= 30_000)
        {
            self.next_ms = 0;
        }
    }

    pub fn deadline_ms(&self) -> u64 {
        self.next_ms
    }

    pub fn is_due(&self, now_ms: u64) -> bool {
        now_ms >= self.next_ms
    }

    pub fn wait_ms(&self, now_ms: u64) -> u64 {
        self.next_ms.saturating_sub(now_ms)
    }

    pub fn updated(&mut self, now_ms: u64, refresh_seconds: u32) -> u64 {
        self.last_check_ms = Some(now_ms);
        self.next_ms = now_ms.saturating_add(u64::from(refresh_seconds) * 1000);
        self.next_ms
    }

    pub fn retry(&mut self, now_ms: u64) {
        self.last_check_ms = Some(now_ms);
        self.next_ms = now_ms.saturating_add(RETRY_MS);
    }
}

#[cfg(feature = "ui")]
pub mod presentation;
#[cfg(test)]
#[path = "../../../tests/apps/trmnl/lib.rs"]
mod tests;
