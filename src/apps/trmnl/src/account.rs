use serde_json::{Value, json};

pub const REFRESH_PRESETS: [u32; 9] = [300, 900, 1800, 3600, 7200, 14400, 21600, 43200, 86400];

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeviceInfo {
    pub name: String,
    pub model: String,
    pub firmware: String,
    pub wifi_band: String,
    pub last_check_in: String,
    pub refresh_seconds: u32,
}

impl DeviceInfo {
    pub fn from_response(body: &[u8]) -> Option<Self> {
        parse_device(&serde_json::from_slice::<Value>(body).ok()?["data"])
    }

    pub fn from_report(report: &str) -> Option<Self> {
        parse_device(&serde_json::from_str::<Value>(report).ok()?)
    }

    pub fn to_report(&self) -> String {
        json!({
            "name": self.name,
            "model_name": self.model,
            "firmware_version": self.firmware,
            "wifi_band": self.wifi_band,
            "hardware_last_ping_at": self.last_check_in,
            "refresh_interval": self.refresh_seconds,
        })
        .to_string()
    }
}

fn parse_device(device: &Value) -> Option<DeviceInfo> {
    let text = |name| {
        device[name]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(100)
            .collect()
    };
    let refresh_seconds = u32::try_from(device["refresh_interval"].as_u64()?).ok()?;
    if !(300..=86400).contains(&refresh_seconds) {
        return None;
    }
    Some(DeviceInfo {
        name: text("name"),
        model: text("model_name"),
        firmware: text("firmware_version"),
        wifi_band: text("wifi_band"),
        last_check_in: text("hardware_last_ping_at"),
        refresh_seconds,
    })
}

pub fn refresh_patch(seconds: u32) -> Option<String> {
    REFRESH_PRESETS
        .contains(&seconds)
        .then(|| json!({"refresh_interval": seconds}).to_string())
}

pub fn interval_label(seconds: u32) -> String {
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (hours, 0, 0) => format!("{hours} h"),
        (0, mins, 0) => format!("{mins} min"),
        (hours, mins, 0) => format!("{hours} h {mins} min"),
        _ => format!("{seconds} s"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_interval_round_trips_and_patch_changes_only_the_requested_field() {
        let body = br#"{"data":{"name":"Office","model_name":"TRMNL X","firmware_version":"0.1.0-mintley","wifi_band":"2.4","refresh_interval":900,"ota_enabled":true}}"#;
        let profile = DeviceInfo::from_response(body).unwrap();
        assert_eq!(profile.refresh_seconds, 900);
        assert_eq!(profile.firmware, "0.1.0-mintley");
        assert_eq!(DeviceInfo::from_report(&profile.to_report()), Some(profile));
        assert_eq!(refresh_patch(1800).unwrap(), r#"{"refresh_interval":1800}"#);
        assert_eq!(refresh_patch(299), None);
    }
}
