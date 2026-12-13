//! Keep one working network in private ESP NVS. Only the OS loop writes it.
use super::{Kind, Radio, console, wifi, wifi_result};
use crate::os::Preferences;
use mintley::os::radio::{Phase, Report, profile::Profile};

const NETWORK: &str = "station";

fn store() -> std::io::Result<Preferences> {
    Preferences::open("mintley_wifi")
}

impl Radio {
    pub(super) fn restore_wifi(&mut self) {
        match store().and_then(|store| store.key(NETWORK).get::<Profile>()) {
            Ok(Some(profile)) => {
                crate::report!("MINTLEY RADIO WIFI SAVED 1");
                if !self.wifi_off && self.start_wifi() {
                    let (ssid, password, c5) = profile.station();
                    wifi_result(wifi::connect(ssid, password, c5).map(|_| ()));
                }
            }
            Ok(None) => crate::report!("MINTLEY RADIO WIFI SAVED 0"),
            Err(_) => self.report_power(Kind::Wifi, "Could not read the saved network."),
        }
    }

    pub(in crate::os) fn observe(&mut self, report: &Report) {
        match report {
            Report::Status(Kind::Wifi, Phase::Connected, _) if self.wifi_online() => {
                if let Some(profile) = self.pending_wifi.take() {
                    if store()
                        .and_then(|store| store.key(NETWORK).set(profile))
                        .is_ok()
                    {
                        crate::report!("MINTLEY RADIO WIFI SAVED 1");
                    } else {
                        self.report_power(Kind::Wifi, "Connected, but could not save Wi-Fi.");
                    }
                }
            }
            Report::Status(Kind::Wifi, Phase::Idle | Phase::Error, _) => self.pending_wifi = None,
            _ => {}
        }
        console::observe(report);
    }

    pub(super) fn forget_wifi(&mut self) -> bool {
        if store()
            .and_then(|store| store.key(NETWORK).remove())
            .is_err()
        {
            self.report_power(Kind::Wifi, "Could not forget the saved network.");
            return false;
        }
        self.pending_wifi = None;
        crate::report!("MINTLEY RADIO WIFI SAVED 0");
        true
    }
}
