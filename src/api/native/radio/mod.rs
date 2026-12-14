use alloc::{format, string::String, vec::Vec};
use core::fmt::{self, Write as _};

use super::keyboard::{self, State};

mod network;
pub use network::{Network, Phase};

const MAX_SSID_BYTES: usize = 32;
const MAX_BLE_NAME_BYTES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Radio {
    Wifi,
    Ble,
}

impl Radio {
    pub fn title(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Ble => "Bluetooth LE",
        }
    }

    fn wire_tag(self) -> &'static str {
        match self {
            Self::Wifi => "WIFI",
            Self::Ble => "BLE",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub rssi: i8,
    pub connectable: bool,
    pub protected: bool,
}

pub enum Report {
    WifiSaved(bool),
    Power(Radio, bool, String),
    Reset(Radio),
    Entry(Radio, Item),
    Status(Radio, Phase, String),
    Pairing(u32, u32),
    PairingEnded(u32),
    Keyboard(State),
    KeyboardClosed,
    KeyboardSubmitted,
    KeyboardLayoutError,
}

impl Report {
    pub fn wifi_entry(ssid: &[u8], rssi: i8, protected: bool) -> Option<Self> {
        if !(1..=MAX_SSID_BYTES).contains(&ssid.len()) {
            return None;
        }
        let mut id = String::with_capacity(ssid.len() * 2);
        write_hex(&mut id, ssid).expect("writing to String is infallible");
        Some(Self::Entry(
            Radio::Wifi,
            Item {
                id,
                name: display_label(ssid),
                rssi,
                connectable: true,
                protected,
            },
        ))
    }

    pub fn ble_entry(
        address: [u8; 6],
        address_type: u8,
        rssi: i8,
        connectable: bool,
        name: &[u8],
    ) -> Option<Self> {
        if address_type > 3 || name.len() > MAX_BLE_NAME_BYTES {
            return None;
        }
        let mut id = String::with_capacity(address.len() * 2 + 1);
        write_hex(&mut id, &address).expect("writing to String is infallible");
        write!(&mut id, "{address_type:x}").expect("writing to String is infallible");
        Some(Self::Entry(
            Radio::Ble,
            Item {
                id,
                name: display_label(name),
                rssi,
                connectable,
                protected: false,
            },
        ))
    }

    pub fn from_line(line: &str) -> Option<Self> {
        if line.trim().starts_with(keyboard::STATE_PREFIX) {
            return match line.trim() {
                keyboard::CLOSED => Some(Self::KeyboardClosed),
                keyboard::SUBMITTED => Some(Self::KeyboardSubmitted),
                keyboard::LAYOUT_ERROR => Some(Self::KeyboardLayoutError),
                line => State::from_line(line).map(Self::Keyboard),
            };
        }
        let mut words = line.trim().strip_prefix("MINTLEY RADIO ")?.splitn(3, ' ');
        let radio = match words.next()? {
            "WIFI" => Radio::Wifi,
            "BLE" => Radio::Ble,
            _ => return None,
        };
        match words.next()? {
            "SAVED" if radio == Radio::Wifi => match words.next()? {
                "1" => Some(Self::WifiSaved(true)),
                "0" => Some(Self::WifiSaved(false)),
                _ => None,
            },
            "POWER" => {
                let text = words.next()?;
                let (state, detail) = text.split_once(' ').unwrap_or((text, ""));
                let enabled = match state {
                    "on" => true,
                    "off" => false,
                    _ => return None,
                };
                Some(Self::Power(
                    radio,
                    enabled,
                    detail.chars().filter(|c| !c.is_control()).collect(),
                ))
            }
            "RESET" => Some(Self::Reset(radio)),
            "PAIR" if radio == Radio::Ble => {
                let (attempt, code) = words.next()?.split_once(' ')?;
                let attempt = pairing_id(attempt)?;
                if code.len() != 6 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                Some(Self::Pairing(attempt, code.parse().ok()?))
            }
            "PAIR_END" if radio == Radio::Ble => {
                Some(Self::PairingEnded(pairing_id(words.next()?)?))
            }
            "ITEM" => {
                let mut fields = words.next()?.split_ascii_whitespace();
                let id = fields.next()?;
                let rssi = fields.next()?.parse().ok()?;
                let flag = match fields.next()? {
                    "0" => false,
                    "1" => true,
                    _ => return None,
                };
                let (name, connectable, protected) = match radio {
                    Radio::Wifi if !id.is_empty() && id.len() <= MAX_SSID_BYTES * 2 => {
                        (decode_label(id)?, true, flag)
                    }
                    Radio::Wifi => return None,
                    Radio::Ble if id.len() == 13 && id.bytes().all(|b| b.is_ascii_hexdigit()) => {
                        let label = fields.next()?;
                        let name = if label == "-" {
                            String::new()
                        } else {
                            decode_label(label)?
                        };
                        (name, flag, false)
                    }
                    Radio::Ble => return None,
                };
                Some(Self::Entry(
                    radio,
                    Item {
                        id: id.into(),
                        name,
                        rssi,
                        connectable,
                        protected,
                    },
                ))
            }
            "STATE" => {
                let text = words.next()?;
                let (state, detail) = text.split_once(' ').unwrap_or((text, ""));
                let state = match state {
                    "idle" => Phase::Idle,
                    "scanning" => Phase::Scanning,
                    "ready" => Phase::Ready,
                    "connecting" => Phase::Connecting,
                    "connected" => Phase::Connected,
                    "error" => Phase::Error,
                    _ => return None,
                };
                Some(Self::Status(
                    radio,
                    state,
                    detail.chars().filter(|c| !c.is_control()).collect(),
                ))
            }
            _ => None,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WifiSaved(saved) => write!(out, "MINTLEY RADIO WIFI SAVED {}", u8::from(*saved)),
            Self::Power(radio, on, notice) => {
                let state = if *on { "on" } else { "off" };
                write!(
                    out,
                    "MINTLEY RADIO {} POWER {state} {notice}",
                    radio.wire_tag()
                )
            }
            Self::Reset(radio) => write!(out, "MINTLEY RADIO {} RESET", radio.wire_tag()),
            Self::Entry(Radio::Wifi, item) => write!(
                out,
                "MINTLEY RADIO WIFI ITEM {} {} {}",
                item.id,
                item.rssi,
                u8::from(item.protected)
            ),
            Self::Entry(Radio::Ble, item) => {
                write!(
                    out,
                    "MINTLEY RADIO BLE ITEM {} {} {} ",
                    item.id,
                    item.rssi,
                    u8::from(item.connectable)
                )?;
                write_ble_name(out, &item.name)
            }
            Self::Status(radio, phase, detail) => {
                let phase = match phase {
                    Phase::Idle => "idle",
                    Phase::Scanning => "scanning",
                    Phase::Ready => "ready",
                    Phase::Connecting => "connecting",
                    Phase::Connected => "connected",
                    Phase::Error => "error",
                };
                write!(out, "MINTLEY RADIO {} STATE {phase}", radio.wire_tag())?;
                if !detail.is_empty() {
                    write!(out, " {detail}")?;
                }
                Ok(())
            }
            Self::Pairing(attempt, code) => {
                write!(out, "MINTLEY RADIO BLE PAIR {attempt} {code:06}")
            }
            Self::PairingEnded(attempt) => write!(out, "MINTLEY RADIO BLE PAIR_END {attempt}"),
            Self::Keyboard(state) => fmt::Display::fmt(state, out),
            Self::KeyboardClosed => out.write_str(keyboard::CLOSED),
            Self::KeyboardSubmitted => out.write_str(keyboard::SUBMITTED),
            Self::KeyboardLayoutError => out.write_str(keyboard::LAYOUT_ERROR),
        }
    }
}

fn write_hex(out: &mut impl fmt::Write, bytes: &[u8]) -> fmt::Result {
    for byte in bytes {
        write!(out, "{byte:02x}")?;
    }
    Ok(())
}

fn write_ble_name(out: &mut fmt::Formatter<'_>, name: &str) -> fmt::Result {
    if name.is_empty() {
        return out.write_str("-");
    }
    if name.len() <= MAX_BLE_NAME_BYTES {
        return write_hex(out, name.as_bytes());
    }
    // Lossy UTF-8 conversion can expand invalid bytes to three-byte replacement
    // characters. Encode those as one invalid byte to fit the legacy field.
    let mut buffer = [0; 4];
    for character in name.chars() {
        if character == char::REPLACEMENT_CHARACTER {
            out.write_str("ff")?;
        } else {
            write_hex(out, character.encode_utf8(&mut buffer).as_bytes())?;
        }
    }
    Ok(())
}

fn pairing_id(text: &str) -> Option<u32> {
    if !text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|&id| id != 0)
}

fn decode_label(hex: &str) -> Option<String> {
    if hex.len() > MAX_BLE_NAME_BYTES * 2
        || !hex.len().is_multiple_of(2)
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    Some(display_label(&bytes))
}

fn display_label(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

#[derive(Debug, Eq, PartialEq)]
pub enum Command {
    ForgetWifi,
    StartPairing(u32),
    AnswerPairing(u32, bool),
    CancelPairing(u32),
    ForgetPairings,
    Power(Radio, bool),
    Scan(Radio),
    Connect(Radio, String),
    Disconnect(Radio),
    OpenKeyboard(String),
    MoveKey(i32),
    MoveRow(i32),
    ActivateKey(i32),
    SelectKey,
    TypeKey(char),
    DeleteKey,
    CloseKeyboard,
}

impl Command {
    /// Decode a Settings command payload without its leading `!` or line ending.
    /// Wi-Fi joins that include a password are private to the platform adapter.
    pub fn decode_payload(payload: &str) -> Option<Self> {
        let (action, argument) = payload
            .split_once(':')
            .map_or((payload, None), |(action, argument)| {
                (action, Some(argument))
            });
        Some(match (action, argument) {
            ("wf", None) => Self::ForgetWifi,
            ("ba", Some(id)) => Self::StartPairing(pairing_id(id)?),
            ("by", Some(answer)) => {
                let (id, allow) = answer.split_once(':')?;
                Self::AnswerPairing(pairing_id(id)?, bool_flag(allow)?)
            }
            ("bx", Some(id)) => Self::CancelPairing(pairing_id(id)?),
            ("bf", None) => Self::ForgetPairings,
            ("wp", Some(flag)) => Self::Power(Radio::Wifi, bool_flag(flag)?),
            ("bp", Some(flag)) => Self::Power(Radio::Ble, bool_flag(flag)?),
            ("ws", None) => Self::Scan(Radio::Wifi),
            ("bs", None) => Self::Scan(Radio::Ble),
            ("wd", None) => Self::Disconnect(Radio::Wifi),
            ("bd", None) => Self::Disconnect(Radio::Ble),
            ("bc", Some(id)) => Self::Connect(Radio::Ble, id.into()),
            ("wc", Some(join)) => {
                let (id, password) = join.split_once(':')?;
                if !password.is_empty() {
                    return None;
                }
                Self::Connect(Radio::Wifi, id.into())
            }
            ("wk", Some(id)) => Self::OpenKeyboard(id.into()),
            ("kl", Some(delta)) => Self::MoveKey(delta.parse().ok()?),
            ("kr", Some(delta)) => Self::MoveRow(delta.parse().ok()?),
            ("ka", Some(index)) => Self::ActivateKey(index.parse().ok()?),
            ("ks", None) => Self::SelectKey,
            ("kt", Some(hex)) => Self::TypeKey(typed_key(hex)?),
            ("kd", None) => Self::DeleteKey,
            ("kx", None) => Self::CloseKeyboard,
            _ => return None,
        })
    }

    pub fn radio(&self) -> Radio {
        match self {
            Self::Power(radio, _)
            | Self::Scan(radio)
            | Self::Connect(radio, _)
            | Self::Disconnect(radio) => *radio,
            Self::StartPairing(_)
            | Self::AnswerPairing(..)
            | Self::CancelPairing(_)
            | Self::ForgetPairings => Radio::Ble,
            Self::ForgetWifi
            | Self::OpenKeyboard(_)
            | Self::MoveKey(_)
            | Self::MoveRow(_)
            | Self::ActivateKey(_)
            | Self::SelectKey
            | Self::TypeKey(_)
            | Self::DeleteKey
            | Self::CloseKeyboard => Radio::Wifi,
        }
    }

    pub fn encode(self) -> String {
        match self {
            Self::ForgetWifi => "!wf\n".into(),
            Self::StartPairing(attempt) => format!("!ba:{attempt}\n"),
            Self::AnswerPairing(attempt, allow) => format!("!by:{attempt}:{}\n", u8::from(allow)),
            Self::CancelPairing(attempt) => format!("!bx:{attempt}\n"),
            Self::ForgetPairings => "!bf\n".into(),
            Self::Power(Radio::Wifi, enabled) => format!("!wp:{}\n", u8::from(enabled)),
            Self::Power(Radio::Ble, enabled) => format!("!bp:{}\n", u8::from(enabled)),
            Self::Scan(Radio::Wifi) => "!ws\n".into(),
            Self::Scan(Radio::Ble) => "!bs\n".into(),
            Self::Disconnect(Radio::Wifi) => "!wd\n".into(),
            Self::Disconnect(Radio::Ble) => "!bd\n".into(),
            Self::Connect(Radio::Ble, id) => format!("!bc:{id}\n"),
            Self::Connect(Radio::Wifi, id) => format!("!wc:{id}:\n"),
            Self::OpenKeyboard(id) => format!("!wk:{id}\n"),
            Self::MoveKey(delta) => format!("!kl:{delta}\n"),
            Self::MoveRow(delta) => format!("!kr:{delta}\n"),
            Self::ActivateKey(index) => format!("!ka:{index}\n"),
            Self::SelectKey => "!ks\n".into(),
            Self::TypeKey(key) => {
                let mut bytes = [0; 4];
                let mut command = String::from("!kt:");
                for byte in key.encode_utf8(&mut bytes).bytes() {
                    write!(&mut command, "{byte:02x}").expect("writing to String is infallible");
                }
                command.push('\n');
                command
            }
            Self::DeleteKey => "!kd\n".into(),
            Self::CloseKeyboard => "!kx\n".into(),
        }
    }
}

fn bool_flag(value: &str) -> Option<bool> {
    match value {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn typed_key(hex: &str) -> Option<char> {
    if !(2..=8).contains(&hex.len())
        || !hex.len().is_multiple_of(2)
        || !hex.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return None;
    }
    let mut bytes = [0; 4];
    let length = hex.len() / 2;
    for (index, byte) in bytes[..length].iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * index..2 * index + 2], 16).ok()?;
    }
    let mut characters = core::str::from_utf8(&bytes[..length]).ok()?.chars();
    let character = characters.next()?;
    (characters.next().is_none() && !character.is_control()).then_some(character)
}

#[cfg(test)]
mod tests {
    use alloc::string::ToString as _;

    use super::{Command, Phase, Radio, Report, State};

    #[test]
    fn radio_reports_keep_the_legacy_wire_format() {
        use Radio::{Ble, Wifi};

        for (report, wire) in [
            (Report::WifiSaved(true), "MINTLEY RADIO WIFI SAVED 1"),
            (Report::WifiSaved(false), "MINTLEY RADIO WIFI SAVED 0"),
            (
                Report::Power(Wifi, true, "".into()),
                "MINTLEY RADIO WIFI POWER on ",
            ),
            (
                Report::Power(Ble, false, "Väntar".into()),
                "MINTLEY RADIO BLE POWER off Väntar",
            ),
            (Report::Reset(Wifi), "MINTLEY RADIO WIFI RESET"),
            (Report::Reset(Ble), "MINTLEY RADIO BLE RESET"),
            (
                Report::Status(Ble, Phase::Idle, "".into()),
                "MINTLEY RADIO BLE STATE idle",
            ),
            (
                Report::Status(Wifi, Phase::Scanning, "".into()),
                "MINTLEY RADIO WIFI STATE scanning",
            ),
            (
                Report::Status(Ble, Phase::Ready, "".into()),
                "MINTLEY RADIO BLE STATE ready",
            ),
            (
                Report::Status(Wifi, Phase::Connecting, "".into()),
                "MINTLEY RADIO WIFI STATE connecting",
            ),
            (
                Report::Status(Wifi, Phase::Connected, "192.0.2.1".into()),
                "MINTLEY RADIO WIFI STATE connected 192.0.2.1",
            ),
            (
                Report::Status(Ble, Phase::Error, "Åtgärd misslyckades".into()),
                "MINTLEY RADIO BLE STATE error Åtgärd misslyckades",
            ),
            (Report::Pairing(17, 7), "MINTLEY RADIO BLE PAIR 17 000007"),
            (Report::PairingEnded(17), "MINTLEY RADIO BLE PAIR_END 17"),
            (
                Report::Keyboard(State::default()),
                "MINTLEY KEYBOARD 12 lower 0 0 us",
            ),
            (Report::KeyboardClosed, "MINTLEY KEYBOARD CLOSED"),
            (Report::KeyboardSubmitted, "MINTLEY KEYBOARD SUBMITTED"),
            (Report::KeyboardLayoutError, "MINTLEY KEYBOARD LAYOUT ERROR"),
        ] {
            assert_eq!(report.to_string(), wire);
            assert_eq!(Report::from_line(wire).unwrap().to_string(), wire);
        }
    }

    #[test]
    fn scan_reports_round_trip_with_raw_wifi_ids_and_readable_names() {
        use Radio::{Ble, Wifi};

        let address = [0xab, 0x01, 0x2a, 0x7f, 0x04, 0x10];
        for (report, radio, label, connectable, protected, wire) in [
            (
                Report::wifi_entry(b"N\0\xff\n!", -43, true),
                Wifi,
                "N�!",
                true,
                true,
                "MINTLEY RADIO WIFI ITEM 4e00ff0a21 -43 1",
            ),
            (
                Report::ble_entry(address, 3, -95, true, "Kök".as_bytes()),
                Ble,
                "Kök",
                true,
                false,
                "MINTLEY RADIO BLE ITEM ab012a7f04103 -95 1 4bc3b66b",
            ),
            (
                Report::ble_entry(address, 0, -20, false, b""),
                Ble,
                "",
                false,
                false,
                "MINTLEY RADIO BLE ITEM ab012a7f04100 -20 0 -",
            ),
        ] {
            let report = report.unwrap();
            assert_eq!(report.to_string(), wire);
            let Report::Entry(kind, item) = report else {
                panic!("expected a scan entry");
            };
            assert_eq!(kind, radio);
            assert_eq!(item.name, label);
            assert_eq!(item.connectable, connectable);
            assert_eq!(item.protected, protected);
            assert!(
                matches!(Report::from_line(wire), Some(Report::Entry(kind, parsed)) if kind == radio && parsed == item)
            );
        }
    }

    #[test]
    fn scan_constructors_bound_inputs_and_handle_malformed_labels() {
        let address = [0; 6];
        assert!(Report::wifi_entry(b"", 0, false).is_none());
        assert!(Report::wifi_entry(&[b'a'; 32], 0, false).is_some());
        assert!(Report::wifi_entry(&[b'a'; 33], 0, false).is_none());
        assert!(Report::ble_entry(address, 4, 0, false, b"").is_none());
        assert!(Report::ble_entry(address, 0, 0, false, &[b'a'; 65]).is_none());

        let unnamed = Report::ble_entry(address, 0, 0, false, b"\x00\n").unwrap();
        assert_eq!(
            unnamed.to_string(),
            "MINTLEY RADIO BLE ITEM 0000000000000 0 0 -"
        );

        // A lossy label can take more bytes than the original advertisement.
        let malformed = Report::ble_entry(address, 2, 0, false, &[0xff; 64]).unwrap();
        let wire = malformed.to_string();
        let Report::Entry(_, item) = malformed else {
            panic!("expected a scan entry");
        };
        assert_eq!(item.name, "�".repeat(64));
        assert!(
            matches!(Report::from_line(&wire), Some(Report::Entry(Radio::Ble, parsed)) if parsed == item)
        );
    }

    #[test]
    fn pairing_reports_require_a_live_attempt_id_and_six_digits() {
        assert!(matches!(
            Report::from_line("MINTLEY RADIO BLE PAIR 17 012345"),
            Some(Report::Pairing(17, 12_345))
        ));
        assert!(matches!(
            Report::from_line("MINTLEY RADIO BLE PAIR_END 17"),
            Some(Report::PairingEnded(17))
        ));
        for line in [
            "MINTLEY RADIO WIFI PAIR 17 012345",
            "MINTLEY RADIO BLE PAIR 0 012345",
            "MINTLEY RADIO BLE PAIR 17 12345",
            "MINTLEY RADIO BLE PAIR 17 1234567",
            "MINTLEY RADIO BLE PAIR 17 +12345",
            "MINTLEY RADIO BLE PAIR_END 17 42",
        ] {
            assert!(Report::from_line(line).is_none());
        }
    }

    #[test]
    fn every_settings_command_round_trips_and_names_its_radio() {
        use Radio::{Ble, Wifi};

        for (command, radio, wire) in [
            (Command::ForgetWifi, Wifi, "!wf\n"),
            (Command::StartPairing(17), Ble, "!ba:17\n"),
            (Command::AnswerPairing(17, false), Ble, "!by:17:0\n"),
            (Command::AnswerPairing(17, true), Ble, "!by:17:1\n"),
            (Command::CancelPairing(17), Ble, "!bx:17\n"),
            (Command::ForgetPairings, Ble, "!bf\n"),
            (Command::Power(Wifi, true), Wifi, "!wp:1\n"),
            (Command::Power(Wifi, false), Wifi, "!wp:0\n"),
            (Command::Power(Ble, true), Ble, "!bp:1\n"),
            (Command::Power(Ble, false), Ble, "!bp:0\n"),
            (Command::Scan(Wifi), Wifi, "!ws\n"),
            (Command::Scan(Ble), Ble, "!bs\n"),
            (Command::Disconnect(Wifi), Wifi, "!wd\n"),
            (Command::Disconnect(Ble), Ble, "!bd\n"),
            (
                Command::Connect(Ble, "0011223344550".into()),
                Ble,
                "!bc:0011223344550\n",
            ),
            (
                Command::Connect(Wifi, "4c6162".into()),
                Wifi,
                "!wc:4c6162:\n",
            ),
            (Command::OpenKeyboard("4c6162".into()), Wifi, "!wk:4c6162\n"),
            (Command::MoveKey(-1), Wifi, "!kl:-1\n"),
            (Command::MoveRow(1), Wifi, "!kr:1\n"),
            (Command::ActivateKey(3), Wifi, "!ka:3\n"),
            (Command::SelectKey, Wifi, "!ks\n"),
            (Command::TypeKey(' '), Wifi, "!kt:20\n"),
            (Command::TypeKey('å'), Wifi, "!kt:c3a5\n"),
            (Command::TypeKey('€'), Wifi, "!kt:e282ac\n"),
            (Command::TypeKey('🦊'), Wifi, "!kt:f09fa68a\n"),
            (Command::DeleteKey, Wifi, "!kd\n"),
            (Command::CloseKeyboard, Wifi, "!kx\n"),
        ] {
            let payload = &wire[1..wire.len() - 1];
            assert_eq!(Command::decode_payload(payload).as_ref(), Some(&command));
            assert_eq!(command.radio(), radio);
            assert_eq!(command.encode(), wire);
        }
    }

    #[test]
    fn rejects_invalid_payloads_and_leaves_radio_identifiers_to_the_adapter() {
        for payload in [
            "",
            "!wf",
            "wf\n",
            "ws:",
            "ks:0",
            "ba",
            "ba:",
            "ba:0",
            "ba:-1",
            "ba:+1",
            "ba: 1",
            "ba:4294967296",
            "by:0:1",
            "by:1",
            "by:1:",
            "by:1:2",
            "by:1:01",
            "by:1:1:0",
            "bx:17:1",
            "wp:",
            "wp:+1",
            "bp:true",
            "wp:1 ",
            "wc",
            "wc:4c6162",
            "wc:4c6162:74657374",
            "wc:4c6162::",
            "kl:",
            "kr:2147483648",
            "ka:1:2",
            "kt:",
            "kt:4",
            "kt:ff",
            "kt:4142",
            "kt:0041",
            "kt:0a",
            "kt:c285",
            "kt:eda080",
            "kt:☃",
            "kt:4142434445",
            "kt:gg",
        ] {
            assert_eq!(Command::decode_payload(payload), None, "{payload:?}");
        }
        for (payload, command) in [
            ("ba:00017", Command::StartPairing(17)),
            ("bx:4294967295", Command::CancelPairing(u32::MAX)),
            ("kt:C3A5", Command::TypeKey('å')),
            ("bc:", Command::Connect(Radio::Ble, "".into())),
            (
                "bc:malformed:id",
                Command::Connect(Radio::Ble, "malformed:id".into()),
            ),
            ("wc::", Command::Connect(Radio::Wifi, "".into())),
            (
                "wc:invalid:",
                Command::Connect(Radio::Wifi, "invalid".into()),
            ),
            ("wk:invalid", Command::OpenKeyboard("invalid".into())),
        ] {
            assert_eq!(Command::decode_payload(payload), Some(command));
        }
    }
}
