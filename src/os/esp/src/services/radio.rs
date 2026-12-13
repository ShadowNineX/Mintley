use std::{
    io::{self, Read, Write},
    net::{Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};

use esp_idf_sys::EspError;
use mintley_core::keyboard::{self, Action as KeyboardAction, Keyboard, Locale};

use crate::storage::KeyboardSettings;
use mintley_esp_drivers::{ble, wifi};

// The longest command holds a hex-encoded SSID and password plus `wc:` and `:`.
const MAX_RADIO_LINE: usize = 4 + 2 * (32 + 63);

enum Line {
    Station(Vec<u8>),
    Command(Vec<u8>),
}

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
    line: Option<Line>,
    keyboard: Option<WifiKeyboard>,
    keyboard_settings: Option<KeyboardSettings>,
    keyboard_locale: Locale,
    station_started: bool,
    ble_started: bool,
    probe_started: bool,
}

impl Radio {
    #[cfg(feature = "trmnl-x")]
    pub fn prepare_sleep(&mut self) -> Result<(), EspError> {
        if self.ble_started {
            ble::prepare_sleep()?;
            self.ble_started = false;
        }
        wifi::prepare_sleep()
    }

    pub fn wifi_online(&self) -> bool {
        wifi::online()
    }

    pub fn open() -> Self {
        let keyboard_settings = KeyboardSettings::open()
            .inspect_err(|error| eprintln!("Keyboard settings unavailable ({error})"))
            .ok();
        let keyboard_locale = keyboard_settings
            .as_ref()
            .and_then(|settings| {
                settings
                    .load()
                    .inspect_err(|error| eprintln!("Could not load keyboard layout ({error})"))
                    .ok()
            })
            .unwrap_or_default();
        Self {
            keyboard_settings,
            keyboard_locale,
            ..Self::default()
        }
    }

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

    fn finish_line(&mut self) {
        match self.line.take() {
            Some(Line::Station(bytes)) => {
                let mut fields = bytes.splitn(2, |&byte| byte == b'\t');
                self.connect_wifi(
                    fields.next().unwrap_or_default(),
                    fields.next().unwrap_or_default(),
                );
            }
            Some(Line::Command(bytes)) if bytes.len() <= MAX_RADIO_LINE => self.command(&bytes),
            _ => (),
        }
    }

    pub fn command(&mut self, bytes: &[u8]) {
        match bytes {
            b"ws" if self.start_wifi() => wifi_result(wifi::scan()),
            b"wd" if self.station_started => wifi_result(wifi::disconnect()),
            b"wd" => mintley_esp_drivers::report!("MINTLEY RADIO WIFI STATE idle"),
            b"bs" if self.start_ble() => ble_result(ble::request_scan()),
            b"bd" if self.ble_started => ble_result(ble::disconnect()),
            b"bd" => mintley_esp_drivers::report!("MINTLEY RADIO BLE STATE idle"),
            bytes if bytes.starts_with(b"wc:") => self.connect_encoded_wifi(&bytes[3..]),
            bytes if bytes.starts_with(b"wk:") => self.open_wifi_keyboard(&bytes[3..]),
            bytes if bytes.starts_with(b"k") => self.edit_wifi_keyboard(bytes),
            bytes if bytes.starts_with(b"bc:") => self.connect_ble(&bytes[3..]),
            _ => (),
        }
    }

    fn open_wifi_keyboard(&mut self, encoded_ssid: &[u8]) {
        let Some((ssid, ssid_len @ 1..=32)) = decode_hex::<32>(encoded_ssid) else {
            self.keyboard = None;
            mintley_esp_drivers::report!("{}", keyboard::CLOSED);
            mintley_esp_drivers::report!("MINTLEY RADIO WIFI STATE error Invalid station settings");
            return;
        };
        let input = Keyboard::new(self.keyboard_locale);
        mintley_esp_drivers::report!("{}", input.state());
        self.keyboard = Some(WifiKeyboard {
            ssid,
            ssid_len,
            input,
        });
    }

    fn edit_wifi_keyboard(&mut self, bytes: &[u8]) {
        let Some(wifi) = self.keyboard.as_mut() else {
            return;
        };
        let Some(action) = apply_keyboard_command(&mut wifi.input, bytes) else {
            return;
        };
        match action {
            KeyboardAction::Editing => mintley_esp_drivers::report!("{}", wifi.input.state()),
            KeyboardAction::SelectLayout(locale) => {
                match self
                    .keyboard_settings
                    .as_ref()
                    .map(|settings| settings.save(locale))
                {
                    Some(Ok(())) => {
                        self.keyboard_locale = locale;
                        wifi.input.set_locale(locale);
                        mintley_esp_drivers::report!("{}", wifi.input.state());
                    }
                    result => {
                        if let Some(Err(error)) = result {
                            eprintln!("Could not save keyboard layout ({error})");
                        }
                        mintley_esp_drivers::report!("{}", wifi.input.state());
                        mintley_esp_drivers::report!("MINTLEY KEYBOARD LAYOUT ERROR");
                    }
                }
            }
            KeyboardAction::Cancel => {
                self.keyboard = None;
                mintley_esp_drivers::report!("{}", keyboard::CLOSED);
            }
            KeyboardAction::Submit => {
                let wifi = self.keyboard.take().unwrap();
                mintley_esp_drivers::report!("{}", keyboard::SUBMITTED);
                self.connect_wifi(&wifi.ssid[..wifi.ssid_len], wifi.input.password());
            }
        }
    }

    fn connect_encoded_wifi(&mut self, bytes: &[u8]) {
        let mut fields = bytes.splitn(2, |&byte| byte == b':');
        let ssid = decode_hex::<32>(fields.next().unwrap_or_default());
        let password = fields.next().and_then(decode_hex::<63>);
        let (Some((ssid, ssid_len)), Some((password, password_len))) = (ssid, password) else {
            mintley_esp_drivers::report!("MINTLEY RADIO WIFI STATE error Invalid station settings");
            return;
        };
        self.connect_wifi(&ssid[..ssid_len], &password[..password_len]);
    }

    fn connect_wifi(&mut self, ssid: &[u8], password: &[u8]) {
        if self.start_wifi() {
            wifi_result(wifi::connect(ssid, password));
        }
    }

    fn start_wifi(&mut self) -> bool {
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
            mintley_esp_drivers::report!("MINTLEY RADIO BLE STATE error Invalid device address");
            return;
        };
        let (Some((address, 6)), Some(address_type @ 0..=3)) =
            (decode_hex::<6>(address), hex_digit(*address_type))
        else {
            mintley_esp_drivers::report!("MINTLEY RADIO BLE STATE error Invalid device address");
            return;
        };
        if self.start_ble() {
            ble_result(ble::connect(address, address_type));
        }
    }

    fn start_ble(&mut self) -> bool {
        if self.ble_started {
            return true;
        }
        // NVS is initialized before the application begins reading radio commands.
        match ble::start() {
            Ok(()) => self.ble_started = true,
            Err(error) => mintley_esp_drivers::report!("MINTLEY RADIO BLE STATE error {error}"),
        }
        self.ble_started
    }

    fn start_probe(&mut self) {
        if self.probe_started || !self.station_started {
            return;
        }
        match thread::Builder::new().stack_size(4096).spawn(|| {
            if let Err(error) = serve_wifi_probe() {
                mintley_esp_drivers::report!("MINTLEY WIFI PROBE ERROR {error}");
            }
        }) {
            Ok(_) => self.probe_started = true,
            Err(error) => mintley_esp_drivers::report!("MINTLEY WIFI PROBE ERROR {error}"),
        }
    }
}

fn apply_keyboard_command(input: &mut Keyboard, bytes: &[u8]) -> Option<KeyboardAction> {
    let command = std::str::from_utf8(bytes).ok()?;
    match command {
        "ks" => return input.select(),
        "kx" => return Some(KeyboardAction::Cancel),
        "kd" => input.delete(),
        _ => {
            let (action, value) = command.split_once(':')?;
            match action {
                "kl" => input.move_focus(value.parse().ok()?),
                "kr" => input.move_row(value.parse().ok()?),
                "ka" => return input.activate(value.parse().ok()?),
                "kt" => {
                    let (encoded, length) = decode_hex::<4>(value.as_bytes())?;
                    let mut characters = std::str::from_utf8(&encoded[..length]).ok()?.chars();
                    let character = characters.next()?;
                    if characters.next().is_some() || character.is_control() {
                        return None;
                    }
                    input.type_char(character);
                }
                _ => return None,
            }
        }
    }
    Some(KeyboardAction::Editing)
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
        mintley_esp_drivers::report!("MINTLEY RADIO WIFI STATE error {error}");
    }
}

fn ble_result(status: i32) {
    if status != 0 {
        mintley_esp_drivers::report!("MINTLEY RADIO BLE STATE error Bluetooth error {status}");
    }
}

fn serve_wifi_probe() -> io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, 8080))?;
    mintley_esp_drivers::report!("MINTLEY WIFI PROBE READY");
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
