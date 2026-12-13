use serde_json::Value;
use std::ffi::CString;

pub const SETUP_URL: &str = "https://trmnl.com/api/setup";
pub const MAX_TOKEN_BYTES: usize = 256;
pub const MAX_FRIENDLY_ID_BYTES: usize = 12;

pub struct DeviceLink {
    pub token: CString,
    pub friendly_id: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SetupError {
    UnknownDevice,
    Invalid,
}

pub fn device_token(value: &str) -> Option<CString> {
    (!value.is_empty()
        && value.len() <= MAX_TOKEN_BYTES
        && value.bytes().all(|ch| ch.is_ascii_graphic()))
    .then(|| CString::new(value).ok())
    .flatten()
}

pub fn friendly_id(value: &str) -> Option<&str> {
    ((6..=MAX_FRIENDLY_ID_BYTES).contains(&value.len())
        && value
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-'))
    .then_some(value)
}

pub fn parse(body: &[u8]) -> Result<DeviceLink, SetupError> {
    let value = serde_json::from_slice::<Value>(body).map_err(|_| SetupError::Invalid)?;
    match super::number(&value["status"]) {
        Some(404) => Err(SetupError::UnknownDevice),
        Some(200) => Ok(DeviceLink {
            token: value["api_key"]
                .as_str()
                .and_then(device_token)
                .ok_or(SetupError::Invalid)?,
            friendly_id: Some(
                value["friendly_id"]
                    .as_str()
                    .and_then(friendly_id)
                    .ok_or(SetupError::Invalid)?
                    .into(),
            ),
        }),
        _ => Err(SetupError::Invalid),
    }
}

#[cfg(test)]
#[path = "../../../../tests/apps/trmnl/setup.rs"]
mod tests;
