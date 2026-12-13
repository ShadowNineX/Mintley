//! A single committed NVS value keeps the radio, SSID and password together.
//! SSIDs and passphrases are byte strings, including UTF-8 keyboard input.
use crate::os::preferences::Record;

#[derive(PartialEq, Eq)]
pub struct Profile(Vec<u8>);

impl Profile {
    pub fn new(ssid: &[u8], password: &[u8], c5: bool) -> Option<Self> {
        if !(1..=32).contains(&ssid.len())
            || ssid.contains(&0)
            || !(password.is_empty() || (8..=63).contains(&password.len()))
            || password.contains(&0)
        {
            return None;
        }
        let mut bytes = Vec::with_capacity(3 + ssid.len() + password.len());
        bytes.extend([u8::from(c5), ssid.len() as u8, password.len() as u8]);
        bytes.extend_from_slice(ssid);
        bytes.extend_from_slice(password);
        Some(Self(bytes))
    }
}

impl Record for Profile {
    const MAX_BYTES: usize = 3 + 32 + 63;
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.0);
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let [route @ 0..=1, name_len, pass_len, data @ ..] = bytes else {
            return None;
        };
        let (ssid, password) = data.split_at_checked(usize::from(*name_len))?;
        if password.len() != usize::from(*pass_len) {
            return None;
        }
        Self::new(ssid, password, *route == 1)
    }
}

impl Profile {
    pub fn station(&self) -> (&[u8], &[u8], bool) {
        let (ssid, password) = self.0[3..].split_at(usize::from(self.0[1]));
        (ssid, password, self.0[0] == 1)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

#[cfg(test)]
#[path = "../../../tests/os/profile.rs"]
mod tests;
