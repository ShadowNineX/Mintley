pub mod account;
pub mod check_in;
mod frame;
pub mod setup;
pub mod wire;

use serde_json::Value;

pub use frame::Frame;

pub const DISPLAY_URL: &str = "https://trmnl.app/api/display";
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024;
pub const MAX_IMAGE_BYTES: usize = 2 * 1024 * 1024;
const DEFAULT_REFRESH_SECONDS: u32 = 1800;
const RETRY_MS: u64 = 60_000;

#[derive(Debug, Eq, PartialEq)]
pub struct Display {
    pub image_url: Option<String>,
    pub filename: Option<String>,
    pub refresh_seconds: u32,
}

#[derive(Debug, Eq, PartialEq)]
pub enum DisplayError {
    Unlinked,
    Invalid,
}

impl Display {
    pub fn parse(response: &[u8]) -> Result<Self, DisplayError> {
        Self::parse_with_http(response, false)
    }

    pub fn parse_with_http(response: &[u8], allow_http: bool) -> Result<Self, DisplayError> {
        let value: Value = serde_json::from_slice(response).map_err(|_| DisplayError::Invalid)?;
        match number(&value["status"]) {
            Some(202) => return Err(DisplayError::Unlinked),
            Some(0 | 200) | None => {}
            _ => return Err(DisplayError::Invalid),
        }
        let refresh_seconds = number(&value["refresh_rate"]).filter(|&seconds| seconds > 0);
        let image_url = match &value["image_url"] {
            Value::Null if refresh_seconds.is_some() => None,
            Value::String(url) if url.is_empty() && refresh_seconds.is_some() => None,
            Value::String(url)
                if url.len() <= 4096
                    && (url.starts_with("https://")
                        || allow_http && url.starts_with("http://")) =>
            {
                Some(url.clone())
            }
            _ => return Err(DisplayError::Invalid),
        };
        let filename = value["filename"]
            .as_str()
            .or_else(|| value["image_name"].as_str())
            .filter(|name| {
                !name.is_empty() && name.len() <= 128 && !name.chars().any(char::is_control)
            })
            .map(str::to_owned);
        Ok(Self {
            image_url,
            filename,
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
}

impl Schedule {
    pub fn restore(&mut self, next_ms: u64) {
        self.next_ms = next_ms;
    }

    pub fn is_due(&self, now_ms: u64) -> bool {
        now_ms >= self.next_ms
    }

    pub fn wait_ms(&self, now_ms: u64) -> u64 {
        self.next_ms.saturating_sub(now_ms)
    }

    pub fn updated(&mut self, now_ms: u64, refresh_seconds: u32) -> u64 {
        self.next_ms = now_ms.saturating_add(u64::from(refresh_seconds) * 1000);
        self.next_ms
    }

    pub fn retry(&mut self, now_ms: u64) {
        self.next_ms = now_ms.saturating_add(RETRY_MS);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_stock_schedule_shapes_and_does_not_apply_device_commands() {
        let response = br#"{"status":0,"image_url":"https://assets.example/frame.png","refresh_rate":"2700","reset_firmware":true,"update_firmware":true}"#;
        let display = Display::parse(response).unwrap();
        assert_eq!(display.refresh_seconds, 2700);
        assert_eq!(
            display.image_url.as_deref(),
            Some("https://assets.example/frame.png")
        );
        let response =
            br#"{"status":200,"image_url":"https://assets.example/frame.bmp","refresh_rate":30}"#;
        assert_eq!(Display::parse(response).unwrap().refresh_seconds, 30);
        assert_eq!(
            Display::parse(br#"{"status":202}"#),
            Err(DisplayError::Unlinked)
        );
        assert_eq!(
            Display::parse(br#"{"image_url":"http://assets.example/frame.png"}"#),
            Err(DisplayError::Invalid)
        );
    }

    #[test]
    fn schedule_only_check_in_preserves_the_current_screen() {
        let response = br#"{"status":0,"image_url":"","refresh_rate":"2700","action":"sleep"}"#;
        let display = Display::parse(response).unwrap();
        assert_eq!(display.image_url, None);
        assert_eq!(display.refresh_seconds, 2700);
        assert_eq!(Display::parse(b"{}"), Err(DisplayError::Invalid));
    }

    #[test]
    fn refreshes_on_the_service_deadline_and_backs_off_after_failure() {
        let mut schedule = Schedule::default();
        assert!(schedule.is_due(0));
        assert_eq!(schedule.updated(1000, 60), 61_000);
        assert!(!schedule.is_due(60_999));
        assert!(schedule.is_due(61_000));
        schedule.retry(61_000);
        assert!(!schedule.is_due(120_999));
        schedule.restore(180_000);
        assert!(schedule.is_due(180_000));
    }
}
#[cfg(feature = "presentation")]
pub mod presentation;
