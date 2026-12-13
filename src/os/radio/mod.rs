use std::fmt::Write as _;

use crate::os::keyboard::State;

mod network;
pub mod profile;
pub use network::{Network, Phase};

pub use crate::os::wire::Radio;

impl Radio {
    pub fn title(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Ble => "Bluetooth LE",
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
    Keyboard(State),
    KeyboardClosed,
    KeyboardSubmitted,
    KeyboardLayoutError,
}

impl Report {
    pub fn from_line(line: &str) -> Option<Self> {
        if line.trim().starts_with("MINTLEY KEYBOARD ") {
            return match line.trim() {
                "MINTLEY KEYBOARD CLOSED" => Some(Self::KeyboardClosed),
                "MINTLEY KEYBOARD SUBMITTED" => Some(Self::KeyboardSubmitted),
                "MINTLEY KEYBOARD LAYOUT ERROR" => Some(Self::KeyboardLayoutError),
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
                    Radio::Wifi if !id.is_empty() && id.len() <= 64 => {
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

fn decode_label(hex: &str) -> Option<String> {
    if hex.len() > 128
        || !hex.len().is_multiple_of(2)
        || !hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let bytes: Vec<_> = (0..hex.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&hex[index..index + 2], 16).unwrap())
        .collect();
    Some(
        String::from_utf8_lossy(&bytes)
            .chars()
            .filter(|c| !c.is_control())
            .collect(),
    )
}

#[derive(Debug, Eq, PartialEq)]
pub enum Command {
    ForgetWifi,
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
    pub fn encode(self) -> String {
        match self {
            Self::ForgetWifi => "!wf\n".into(),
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
