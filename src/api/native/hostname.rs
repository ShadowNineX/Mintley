use alloc::{format, string::String, vec::Vec};

use super::preferences::Record;

/// One display name shared by the device radios. The length also fits in
/// Bluetooth LE's legacy advertisement alongside the GAP flags.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hostname(String);

impl Hostname {
    pub const MAX_BYTES: usize = 26;

    pub fn parse(name: &str) -> Option<Self> {
        let name = name.trim();
        let bytes = name.as_bytes();
        (bytes.len() <= Self::MAX_BYTES
            && bytes.first()?.is_ascii_alphanumeric()
            && bytes.last()?.is_ascii_alphanumeric()
            && bytes
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'-')))
        .then(|| Self(name.into()))
    }

    pub fn for_device(model: &str) -> Self {
        Self::parse(&format!("{model} Mintley")).unwrap_or_default()
    }

    pub fn display(&self) -> &str {
        &self.0
    }

    pub fn wifi(&self) -> String {
        self.0
            .bytes()
            .map(|byte| {
                if byte == b' ' {
                    '-'
                } else {
                    char::from(byte.to_ascii_lowercase())
                }
            })
            .collect()
    }

    pub fn is_wifi_label(label: &str) -> bool {
        let bytes = label.as_bytes();
        let edge = |byte: &u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        bytes.len() <= Self::MAX_BYTES
            && bytes.first().is_some_and(edge)
            && bytes.last().is_some_and(edge)
            && bytes.iter().all(|byte| edge(byte) || *byte == b'-')
    }
}

impl Default for Hostname {
    fn default() -> Self {
        Self("Mintley".into())
    }
}

impl Record for Hostname {
    const MAX_BYTES: usize = Hostname::MAX_BYTES;

    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.display().as_bytes());
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        Self::parse(core::str::from_utf8(bytes).ok()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_default_and_custom_name_share_a_dns_label() {
        let default = Hostname::for_device("TRMNL X");
        assert_eq!(default.display(), "TRMNL X Mintley");
        assert_eq!(default.wifi(), "trmnl-x-mintley");
        let name = Hostname::parse(" Desk Display-2 ").unwrap();
        assert_eq!(name.display(), "Desk Display-2");
        assert_eq!(name.wifi(), "desk-display-2");
        let mut encoded = Vec::new();
        name.encode(&mut encoded);
        assert_eq!(Hostname::decode(&encoded), Some(name));
    }

    #[test]
    fn applies_the_advertisement_and_dns_constraints() {
        assert!(Hostname::parse("X").is_some());
        assert!(Hostname::parse(&"A".repeat(26)).is_some());
        for invalid in ["", "-edge", "edge-", "A_B", "x.example", "ä", "A\nB"] {
            assert!(Hostname::parse(invalid).is_none());
        }
        assert!(Hostname::parse(&"A".repeat(27)).is_none());
        assert!(Hostname::decode(&[0xff]).is_none());
    }
}
