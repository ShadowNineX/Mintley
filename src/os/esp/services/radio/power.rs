//! An enabled radio starts on demand. Off blocks every entry point, including
//! console shortcuts. The device owns the switches, even under emulation.
use super::{Kind, Radio, ble, wifi};
use crate::os::services::ssh;
use mintley::os::filesystem;
use std::{
    fs,
    io::{self, Read},
};

fn setting(kind: Kind) -> &'static str {
    match kind {
        Kind::Wifi => "/etc/wifi",
        Kind::Ble => "/etc/bluetooth",
    }
}

fn enabled(kind: Kind) -> io::Result<bool> {
    let path = filesystem::path(setting(kind))?;
    let mut file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    };
    let mut buf = [0; 8];
    let count = file.read(&mut buf)?;
    match buf[..count].trim_ascii() {
        b"on" => Ok(true),
        b"off" => Ok(false),
        _ => Err(io::Error::other("expected on or off")),
    }
}

impl Radio {
    pub(super) fn load_power(&mut self) {
        for kind in [Kind::Wifi, Kind::Ble] {
            let state = enabled(kind);
            *self.off_mut(kind) = !matches!(state, Ok(true));
            self.report_power(
                kind,
                if state.is_err() {
                    "Can't read setting. Radio off."
                } else {
                    ""
                },
            );
        }
    }

    fn off_mut(&mut self, kind: Kind) -> &mut bool {
        match kind {
            Kind::Wifi => &mut self.wifi_off,
            Kind::Ble => &mut self.ble_off,
        }
    }

    pub(super) fn report_power(&self, kind: Kind, notice: &str) {
        let (tag, off) = match kind {
            Kind::Wifi => ("WIFI", self.wifi_off),
            Kind::Ble => ("BLE", self.ble_off),
        };
        let state = if off { "off" } else { "on" };
        crate::report!("MINTLEY RADIO {tag} POWER {state} {notice}");
    }

    pub(super) fn set_power(&mut self, kind: Kind, on: bool) {
        if *self.off_mut(kind) != on {
            return self.report_power(kind, "");
        }
        if !on {
            match kind {
                Kind::Wifi => {
                    if ssh::active() {
                        return self.report_power(kind, "Stop SSH before turning off Wi-Fi.");
                    }
                    if self.station_started && wifi::power_off().is_err() {
                        return self.report_power(
                            kind,
                            "Wi-Fi is busy. Try again after the transfer or scan.",
                        );
                    }
                    self.keyboard = None;
                    self.pending_wifi = None;
                }
                Kind::Ble if self.ble_started => {
                    if ble::power_off().is_err() {
                        return self.report_power(kind, "Bluetooth could not stop. Try again.");
                    }
                    self.ble_started = false;
                }
                Kind::Ble => {}
            }
        }
        *self.off_mut(kind) = !on;
        let value = if on { "on\n" } else { "off\n" };
        let saved = filesystem::path(setting(kind)).and_then(|path| fs::write(path, value));
        self.report_power(
            kind,
            if saved.is_ok() {
                ""
            } else {
                "Changed until restart. Could not save setting."
            },
        );
        if kind == Kind::Wifi && on {
            self.restore_wifi();
        }
    }
}
