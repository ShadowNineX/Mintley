#[cfg(not(feature = "trmnl-x"))]
use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};

use esp_idf_sys::EspError;
use mintley::os::keyboard::{Action as KeyboardAction, Keyboard};
use mintley::os::radio::{Command, Phase, Radio as Kind, Report, profile::Profile};

pub(in crate::os) mod console;
mod power;
mod saved;
use crate::drivers::{ble, wifi};
use crate::os::storage::KeyboardSettings;
use crate::reports;

// The longest command holds a hex-encoded SSID and password plus `wc:` and `:`.
#[cfg(not(feature = "trmnl-x"))]
const MAX_RADIO_LINE: usize = 4 + 2 * (32 + 63);

#[cfg(not(feature = "trmnl-x"))]
enum Line {
    Station(Vec<u8>),
    Command(Vec<u8>),
}

#[cfg(not(feature = "trmnl-x"))]
impl Line {
    fn bytes_mut(&mut self) -> &mut Vec<u8> {
        match self {
            Self::Station(bytes) | Self::Command(bytes) => bytes,
        }
    }
}

struct WifiKeyboard {
    ssid: [u8; 32],
    ssid_len: usize,
    input: Keyboard,
}

#[derive(Default)]
pub struct Radio {
    wifi_off: bool,
    ble_off: bool,
    #[cfg(not(feature = "trmnl-x"))]
    line: Option<Line>,
    keyboard: Option<WifiKeyboard>,
    pending_wifi: Option<Profile>,
    station_started: bool,
    ble_started: bool,
    parked_peer: Option<ble::Peer>,
    #[cfg(not(feature = "trmnl-x"))]
    probe_started: bool,
}

impl super::sensor::Link for Radio {
    fn busy(&self) -> bool {
        self.ble_started && (ble::starting() || ble::connecting())
    }

    fn restoring(&mut self, peer: [u8; 6]) -> bool {
        let Some(saved) = self.parked_peer.filter(|p| p.address == peer) else {
            return false;
        };
        if self.ble_off || !self.start_ble() {
            return false;
        }
        if ble::starting() {
            return true;
        }
        // Consume once. A failed connection must never start a retry loop,
        // search for another peer, or switch the user's current selection.
        self.parked_peer = None;
        let result = ble::connect(saved.address, saved.address_type);
        ble_result(result);
        result == 0
    }
}

impl Radio {
    pub fn park_ble(&mut self) -> Result<(), EspError> {
        if self.ble_started {
            let peer = ble::connected_peer();
            ble::power_off()?;
            self.ble_started = false;
            self.parked_peer = peer;
            reports::status(Kind::Ble, Phase::Idle, "");
        }
        Ok(())
    }

    pub fn wifi_online(&self) -> bool {
        !self.wifi_off && wifi::online()
    }

    #[cfg(feature = "trmnl-x")]
    pub fn pairing_active(&self) -> bool {
        self.ble_started && ble::pairing_active()
    }

    pub fn open() -> Self {
        let mut service = Self::default();
        service.set_hostname(&super::storage::hostname());
        service.load_power();
        service.restore_wifi();
        service
    }

    pub fn set_hostname(&self, name: &mintley::api::native::hostname::Hostname) {
        wifi::set_hostname(&name.wifi());
        ble::set_hostname(name.display());
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub fn handle(&mut self, byte: u8) -> bool {
        if let Some(line) = &mut self.line {
            let bytes = line.bytes_mut();
            match byte {
                b'\r' => (),
                b'\n' => self.finish_line(),
                _ if bytes.len() <= MAX_RADIO_LINE => bytes.push(byte),
                _ => (),
            }
            return true;
        }

        match byte {
            b'w' => self.line = Some(Line::Station(Vec::new())),
            b'!' => self.line = Some(Line::Command(Vec::new())),
            b'r' => {
                self.start_ble();
            }
            b'd' => self.start_probe(),
            _ => return false,
        }
        true
    }

    #[cfg(not(feature = "trmnl-x"))]
    fn finish_line(&mut self) {
        match self.line.take() {
            Some(Line::Station(bytes)) => {
                // The emulator's launch-time AP is a temporary fixture. It
                // must never overwrite a network chosen through Settings.
                if wifi::station_requested() || !self.start_wifi() {
                    return;
                }
                let mut fields = bytes.splitn(2, |&byte| byte == b'\t');
                wifi_result(
                    wifi::connect(
                        fields.next().unwrap_or_default(),
                        fields.next().unwrap_or_default(),
                        false,
                    )
                    .map(|_| ()),
                );
            }
            Some(Line::Command(bytes)) if bytes.len() <= MAX_RADIO_LINE => {
                self.serial_command(&bytes);
            }
            _ => (),
        }
    }

    #[cfg(not(feature = "trmnl-x"))]
    fn serial_command(&mut self, bytes: &[u8]) {
        // Keep legacy emulator station credentials in the byte adapter.
        let legacy_wifi = bytes.strip_prefix(b"wc:");
        let command = match legacy_wifi {
            Some(fields) if fields.splitn(2, |&byte| byte == b':').nth(1) != Some(&[]) => None,
            _ => std::str::from_utf8(bytes)
                .ok()
                .and_then(Command::decode_payload),
        };
        if let Some(command) = command {
            self.command(command);
        } else if let Some(fields) = legacy_wifi {
            if self.wifi_off {
                self.report_power(Kind::Wifi, "");
            } else {
                self.connect_encoded_wifi(fields);
            }
        } else if bytes.starts_with(b"bc:") {
            // Typed dispatch also clears a parked peer for invalid legacy addresses.
            self.command(Command::Connect(Kind::Ble, String::new()));
        } else if bytes.starts_with(b"wk:") {
            self.command(Command::OpenKeyboard(String::new()));
        } else if self.wifi_off && matches!(bytes.first(), Some(b'w' | b'k')) {
            self.report_power(Kind::Wifi, "");
        } else if self.ble_off && bytes.first() == Some(&b'b') {
            self.report_power(Kind::Ble, "");
        }
    }

    pub fn command(&mut self, command: Command) {
        if matches!(
            &command,
            Command::Disconnect(Kind::Ble)
                | Command::Power(Kind::Ble, false)
                | Command::Scan(Kind::Ble)
                | Command::Connect(Kind::Ble, _)
        ) {
            self.parked_peer = None;
        }
        let kind = command.radio();
        let disabled = match kind {
            Kind::Wifi => self.wifi_off,
            Kind::Ble => self.ble_off,
        };
        match command {
            Command::ForgetWifi => {
                self.forget_wifi();
            }
            Command::Power(kind, enabled) => self.set_power(kind, enabled),
            Command::StartPairing(attempt) if attempt != 0 => self.start_pairing(attempt),
            _ if disabled => self.report_power(kind, ""),
            Command::Scan(Kind::Wifi) if self.start_wifi() => wifi_result(wifi::scan()),
            Command::Disconnect(Kind::Wifi) if self.station_started => {
                self.pending_wifi = None;
                wifi_result(wifi::disconnect());
            }
            Command::Disconnect(Kind::Wifi) => reports::status(Kind::Wifi, Phase::Idle, ""),
            Command::Scan(Kind::Ble) if self.start_ble() => ble_result(ble::request_scan()),
            Command::ForgetPairings if self.start_ble() => match ble::forget_pairings() {
                0 => {
                    self.parked_peer = None;
                    // Dropping the host also clears the controller's cached peer IRKs.
                    if ble::power_off().is_ok() {
                        self.ble_started = false;
                    }
                    reports::status(Kind::Ble, Phase::Idle, "Pairings cleared");
                }
                _ => self.report_power(Kind::Ble, "Could not clear Bluetooth pairings."),
            },
            Command::Disconnect(Kind::Ble) if self.ble_started => ble_result(ble::disconnect()),
            Command::Disconnect(Kind::Ble) => reports::status(Kind::Ble, Phase::Idle, ""),
            Command::AnswerPairing(attempt, allow) if attempt != 0 && self.ble_started => {
                ble::answer_pairing(attempt, allow);
            }
            Command::CancelPairing(attempt) if attempt != 0 && self.ble_started => {
                ble::cancel_pairing(attempt);
            }
            Command::Connect(Kind::Wifi, id) => {
                if let Some((ssid, len)) = decode_hex::<32>(id.as_bytes()) {
                    self.connect_wifi(&ssid[..len], &[]);
                } else {
                    invalid_station_settings();
                }
            }
            Command::Connect(Kind::Ble, id) => self.connect_ble(id.as_bytes()),
            Command::OpenKeyboard(id) => self.open_wifi_keyboard(id.as_bytes()),
            command @ (Command::MoveKey(_)
            | Command::MoveRow(_)
            | Command::ActivateKey(_)
            | Command::SelectKey
            | Command::TypeKey(_)
            | Command::DeleteKey
            | Command::CloseKeyboard) => self.edit_wifi_keyboard(command),
            Command::Scan(_)
            | Command::ForgetPairings
            | Command::StartPairing(_)
            | Command::AnswerPairing(..)
            | Command::CancelPairing(_) => (),
        }
    }

    fn start_pairing(&mut self, attempt: u32) {
        if self.start_ble() {
            let result = ble::request_pairing(attempt);
            if result == 0 {
                return;
            }
            let notice = if result == esp_idf_sys::BLE_HS_EBUSY as i32 {
                "Finish the current Bluetooth operation first."
            } else {
                "Could not start Bluetooth pairing."
            };
            self.report_power(Kind::Ble, notice);
        }
        reports::radio(Report::PairingEnded(attempt));
    }

    fn open_wifi_keyboard(&mut self, encoded_ssid: &[u8]) {
        let Some((ssid, ssid_len @ 1..=32)) = decode_hex::<32>(encoded_ssid) else {
            self.keyboard = None;
            reports::radio(Report::KeyboardClosed);
            invalid_station_settings();
            return;
        };
        let input = Keyboard::new(KeyboardSettings::load().unwrap_or_default());
        reports::radio(Report::Keyboard(input.state()));
        self.keyboard = Some(WifiKeyboard {
            ssid,
            ssid_len,
            input,
        });
    }

    fn edit_wifi_keyboard(&mut self, command: Command) {
        let Some(wifi) = self.keyboard.as_mut() else {
            return;
        };
        let Some(action) = apply_keyboard_command(&mut wifi.input, command) else {
            return;
        };
        match action {
            KeyboardAction::Editing => reports::radio(Report::Keyboard(wifi.input.state())),
            KeyboardAction::SelectLayout(locale) => match KeyboardSettings::save(locale) {
                Ok(()) => {
                    wifi.input.set_locale(locale);
                    reports::radio(Report::Keyboard(wifi.input.state()));
                }
                Err(error) => {
                    eprintln!("Could not save keyboard layout ({error})");
                    reports::radio(Report::Keyboard(wifi.input.state()));
                    reports::radio(Report::KeyboardLayoutError);
                }
            },
            KeyboardAction::Cancel => {
                self.keyboard = None;
                reports::radio(Report::KeyboardClosed);
            }
            KeyboardAction::Submit => {
                let wifi = self.keyboard.take().unwrap();
                reports::radio(Report::KeyboardSubmitted);
                self.connect_wifi(&wifi.ssid[..wifi.ssid_len], wifi.input.password());
            }
        }
    }

    #[cfg(not(feature = "trmnl-x"))]
    fn connect_encoded_wifi(&mut self, bytes: &[u8]) {
        let mut fields = bytes.splitn(2, |&byte| byte == b':');
        let ssid = decode_hex::<32>(fields.next().unwrap_or_default());
        let password = fields.next().and_then(decode_hex::<63>);
        let (Some((ssid, ssid_len)), Some((password, password_len))) = (ssid, password) else {
            invalid_station_settings();
            return;
        };
        self.connect_wifi(&ssid[..ssid_len], &password[..password_len]);
    }

    fn connect_wifi(&mut self, ssid: &[u8], password: &[u8]) {
        if self.start_wifi() {
            match wifi::connect(ssid, password, false) {
                Ok(c5) => self.pending_wifi = Profile::new(ssid, password, c5),
                Err(error) => wifi_result(Err(error)),
            }
        }
    }

    fn start_wifi(&mut self) -> bool {
        if self.wifi_off {
            self.report_power(Kind::Wifi, "");
            return false;
        }
        if !self.station_started {
            // NVS is initialized before the application begins reading radio commands.
            let result = wifi::start();
            self.station_started = result.is_ok();
            wifi_result(result);
        }
        self.station_started
    }

    fn connect_ble(&mut self, bytes: &[u8]) {
        let [address @ .., address_type] = bytes else {
            reports::status(Kind::Ble, Phase::Error, "Invalid device address");
            return;
        };
        let (Some((address, 6)), Some(address_type @ 0..=3)) =
            (decode_hex::<6>(address), hex_digit(*address_type))
        else {
            reports::status(Kind::Ble, Phase::Error, "Invalid device address");
            return;
        };
        if self.start_ble() {
            ble_result(ble::connect(address, address_type));
        }
    }

    fn start_ble(&mut self) -> bool {
        if self.ble_off {
            self.report_power(Kind::Ble, "");
            return false;
        }
        if self.ble_started {
            return true;
        }
        // NVS is initialized before the application begins reading radio commands.
        match ble::start() {
            Ok(()) => self.ble_started = true,
            Err(error) => reports::status(Kind::Ble, Phase::Error, error.to_string()),
        }
        self.ble_started
    }

    #[cfg(not(feature = "trmnl-x"))]
    fn start_probe(&mut self) {
        if self.probe_started || !self.station_started || self.wifi_off {
            return;
        }
        match thread::Builder::new().stack_size(4096).spawn(|| {
            if let Err(error) = serve_wifi_probe() {
                println!("MINTLEY WIFI PROBE ERROR {error}");
            }
        }) {
            Ok(_) => self.probe_started = true,
            Err(error) => println!("MINTLEY WIFI PROBE ERROR {error}"),
        }
    }
}

fn apply_keyboard_command(input: &mut Keyboard, command: Command) -> Option<KeyboardAction> {
    match command {
        Command::SelectKey => return input.select(),
        Command::CloseKeyboard => return Some(KeyboardAction::Cancel),
        Command::DeleteKey => input.delete(),
        Command::MoveKey(delta) => input.move_focus(delta),
        Command::MoveRow(delta) => input.move_row(delta),
        Command::ActivateKey(index) => return input.activate(index),
        Command::TypeKey(character) if !character.is_control() => input.type_char(character),
        _ => return None,
    }
    Some(KeyboardAction::Editing)
}

fn invalid_station_settings() {
    reports::status(Kind::Wifi, Phase::Error, "Invalid station settings");
}

fn decode_hex<const N: usize>(text: &[u8]) -> Option<([u8; N], usize)> {
    if text.len() % 2 != 0 || text.len() > N * 2 {
        return None;
    }
    let mut decoded = [0; N];
    for (byte, pair) in decoded.iter_mut().zip(text.chunks_exact(2)) {
        *byte = (hex_digit(pair[0])? << 4) | hex_digit(pair[1])?;
    }
    Some((decoded, text.len() / 2))
}

fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn wifi_result(result: Result<(), EspError>) {
    if let Err(error) = result {
        reports::status(Kind::Wifi, Phase::Error, error.to_string());
    }
}

fn ble_result(status: i32) {
    if status != 0 {
        reports::status(Kind::Ble, Phase::Error, format!("Bluetooth error {status}"));
    }
}

#[cfg(not(feature = "trmnl-x"))]
fn serve_wifi_probe() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 8080))?;
    println!("MINTLEY WIFI PROBE READY");
    for connection in listener.incoming() {
        let mut stream = connection?;
        let timeout = Some(Duration::from_secs(2));
        if stream.set_read_timeout(timeout).is_err() || stream.set_write_timeout(timeout).is_err() {
            continue;
        }
        // Test the connection with an HTTP client. The probe returns a constant string.
        let mut request = [0; 256];
        if stream.read(&mut request).is_ok_and(|count| count > 0) {
            let _ = stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 8\r\nConnection: close\r\n\r\nMintley\n",
            );
        }
    }
    Ok(())
}
