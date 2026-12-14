use mintley_api::native::preferences::Record;
use serde_json::Value;
use std::ffi::CString;

pub const SETUP_URL: &str = "https://trmnl.com/api/setup";
pub const MAX_TOKEN_BYTES: usize = 256;
pub const MAX_FRIENDLY_ID_BYTES: usize = 12;

pub struct DeviceLink {
    pub token: CString,
    pub friendly_id: Option<String>,
}

impl Record for DeviceLink {
    const MAX_BYTES: usize = 3 + MAX_TOKEN_BYTES + MAX_FRIENDLY_ID_BYTES;

    fn encode(&self, output: &mut Vec<u8>) {
        let token = self.token.as_bytes();
        output.push(1);
        output.extend_from_slice(&(token.len() as u16).to_le_bytes());
        output.extend_from_slice(token);
        if let Some(id) = &self.friendly_id {
            output.extend_from_slice(id.as_bytes());
        }
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let [1, lo, hi, tail @ ..] = bytes else {
            return None;
        };
        let (token, id) = tail.split_at_checked(usize::from(u16::from_le_bytes([*lo, *hi])))?;
        Some(Self {
            token: device_token(std::str::from_utf8(token).ok()?)?,
            friendly_id: if id.is_empty() {
                None
            } else {
                Some(friendly_id(std::str::from_utf8(id).ok()?)?.to_owned())
            },
        })
    }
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

pub fn format_mac(address: [u8; 6]) -> Option<String> {
    let [a, b, c, d, e, f] = address;
    (address != [0; 6] && a & 1 == 0)
        .then(|| format!("{a:02X}:{b:02X}:{c:02X}:{d:02X}:{e:02X}:{f:02X}"))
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
#[path = "../../../tests/apps/trmnl/setup.rs"]
mod tests;
