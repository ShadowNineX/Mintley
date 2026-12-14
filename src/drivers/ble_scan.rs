//! Collect one bounded result per Bluetooth LE identity during an active scan.

const MAX_DEVICES: usize = 96;
// A legacy packet has 31 bytes, including the length and type of the name field.
const MAX_NAME: usize = 29;
const SHORT_NAME: u8 = 0x08;
const COMPLETE_NAME: u8 = 0x09;

pub struct Observation<'a> {
    pub address: [u8; 6],
    pub address_type: u8,
    pub rssi: i8,
    pub connectable: bool,
    pub data: &'a [u8],
}

pub struct Device {
    pub address: [u8; 6],
    pub address_type: u8,
    pub rssi: i8,
    pub connectable: bool,
    name: [u8; MAX_NAME],
    name_len: u8,
    complete_name: bool,
}

impl Device {
    pub fn name(&self) -> &[u8] {
        &self.name[..usize::from(self.name_len)]
    }

    fn update(&mut self, observation: Observation<'_>) {
        self.connectable |= observation.connectable;
        // A value of 127 means the RSSI is unavailable.
        if observation.rssi != 127 && (self.rssi == 127 || self.rssi < observation.rssi) {
            self.rssi = observation.rssi;
        }
        let Some((name, complete)) = local_name(observation.data) else {
            return;
        };
        if (complete, name.len()) > (self.complete_name, usize::from(self.name_len)) {
            self.name[..name.len()].copy_from_slice(name);
            self.name_len = name.len() as u8;
            self.complete_name = complete;
        }
    }
}

pub struct ScanResults(Vec<Device>);

impl ScanResults {
    pub fn try_new() -> Result<Self, std::collections::TryReserveError> {
        let mut devices = Vec::new();
        devices.try_reserve_exact(MAX_DEVICES)?;
        Ok(Self(devices))
    }

    pub fn observe(&mut self, observation: Observation<'_>) {
        if let Some(device) = self.0.iter_mut().find(|device| {
            device.address == observation.address && device.address_type == observation.address_type
        }) {
            device.update(observation);
        } else if self.0.len() < MAX_DEVICES {
            let mut device = Device {
                address: observation.address,
                address_type: observation.address_type,
                rssi: observation.rssi,
                connectable: false,
                name: [0; MAX_NAME],
                name_len: 0,
                complete_name: false,
            };
            device.update(observation);
            self.0.push(device);
        }
    }

    pub fn devices(&self) -> &[Device] {
        &self.0
    }
}

fn local_name(mut data: &[u8]) -> Option<(&[u8], bool)> {
    let mut shortened = None;
    while let Some((&length, rest)) = data.split_first() {
        let length = usize::from(length);
        if length == 0 || length > rest.len() {
            break;
        }
        let (field, trailing) = rest.split_at(length);
        data = trailing;
        let (&kind, name) = field.split_first()?;
        if matches!(kind, SHORT_NAME | COMPLETE_NAME)
            && name.len() <= MAX_NAME
            && std::str::from_utf8(name)
                .is_ok_and(|text| text.chars().any(|c| !c.is_control() && !c.is_whitespace()))
        {
            if kind == COMPLETE_NAME {
                return Some((name, true));
            }
            if shortened.is_none_or(|(earlier, _): (&[u8], bool)| earlier.len() < name.len()) {
                shortened = Some((name, false));
            }
        }
    }
    shortened
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_responses_merge_names_with_connectability_and_ignore_repeats() {
        let mut scan = ScanResults::try_new().unwrap();
        let address = [1, 2, 3, 4, 5, 6];
        let observe = |scan: &mut ScanResults, address_type, rssi, connectable, data| {
            scan.observe(Observation {
                address,
                address_type,
                rssi,
                connectable,
                data,
            });
        };
        for _ in 0..10 {
            observe(&mut scan, 0, -57, true, b"\x02\x01\x06\x06\x08Short");
        }
        observe(&mut scan, 0, -59, false, b"\x07\x09Sensor");
        observe(&mut scan, 0, 127, false, b"\x0b\x08Sensor Xyz");
        observe(&mut scan, 0, -55, true, b"");
        observe(&mut scan, 1, -64, false, b"\x06\x09Other");
        let [sensor, other] = scan.devices() else {
            panic!("advertisements must be grouped by address and address type");
        };
        assert_eq!(sensor.name(), b"Sensor");
        assert!(sensor.connectable);
        assert_eq!(sensor.rssi, -55);
        assert_eq!(other.name(), b"Other");
        assert!(!other.connectable);
    }

    #[test]
    fn malformed_fields_keep_earlier_names_and_blank_names_are_ignored() {
        assert_eq!(
            local_name(b"\x04\x08Old\x07\x09X"),
            Some((&b"Old"[..], false))
        );
        assert_eq!(local_name(b"\x03\x09 \t\x00"), None);
        assert_eq!(local_name(b"\x03\x09\xff\x00"), None);
        assert_eq!(
            local_name(b"\x04\x08Old\x04\x09New\x00"),
            Some((&b"New"[..], true))
        );
    }

    #[test]
    fn distinct_peer_count_is_bounded_even_when_reports_repeat() {
        let mut scan = ScanResults::try_new().unwrap();
        for address_byte in 0..=u8::MAX {
            scan.observe(Observation {
                address: [address_byte; 6],
                address_type: 0,
                rssi: -60,
                connectable: false,
                data: b"",
            });
        }
        assert_eq!(scan.devices().len(), MAX_DEVICES);
        scan.observe(Observation {
            address: [0; 6],
            address_type: 0,
            rssi: -42,
            connectable: true,
            data: b"\x04\x09New",
        });
        assert_eq!(scan.devices()[0].name(), b"New");
        assert!(scan.devices()[0].connectable);
    }
}
