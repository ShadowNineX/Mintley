//! The C5 is a single, half-duplex ESP-AT command port shared by association,
//! scans and outgoing TCP. Holding RADIO keeps the UART alive until the end of
//! a transaction. The OS can defer sleep without waiting on a network timeout.

mod tunnel;
mod uart;

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::SeqCst},
};

use esp_idf_sys::{self as sys, EspError};
use mintley::{
    api::native::radio::{Phase, Radio as Kind, Report},
    drivers::modem::{AccessPoint, Error, Link, collect_network},
};

use crate::{drivers::panel, reports};

pub(crate) use tunnel::Tunnel;

static ONLINE: AtomicBool = AtomicBool::new(false);
static RADIO: Mutex<Radio> = Mutex::new(Radio {
    link: None,
    networks: Vec::new(),
    resume_command: None,
});

pub(crate) fn busy() -> EspError {
    EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>()
}

struct Radio {
    link: Option<Link<uart::Uart>>,
    networks: Vec<AccessPoint>,
    // Kept in RAM across light sleep only. Never log the command or persist
    // credentials on the companion chip.
    resume_command: Option<Vec<u8>>,
}

impl Radio {
    fn open(&mut self) -> Result<&mut Link<uart::Uart>, Error> {
        if self.link.is_none() {
            self.link = Some(uart::open().inspect_err(|_| {
                let _ = panel::modem_off();
            })?);
        }
        self.link.as_mut().ok_or(Error::Io)
    }

    fn power_down(&mut self) -> Result<(), EspError> {
        ONLINE.store(false, SeqCst);
        if self.link.is_some() {
            panel::modem_off()?;
            self.link = None;
        }
        Ok(())
    }

    fn lost(&mut self) {
        self.resume_command = None;
        let _ = self.power_down();
        reports::status(Kind::Wifi, Phase::Error, "Connection lost");
    }
}

pub(crate) fn online() -> bool {
    ONLINE.load(SeqCst)
}

/// Never occupy the modem while waiting for an NTP response. A concurrent
/// transfer owns the UART until it finishes, so defer sampling in that case.
pub(crate) fn time_command(start: bool) -> Result<Option<u64>, Error> {
    let mut radio = RADIO.try_lock().map_err(|_| Error::Io)?;
    let link = radio
        .link
        .as_mut()
        .filter(|link| link.online)
        .ok_or(Error::Io)?;
    let result = if start {
        link.start_sntp().map(|_| None)
    } else {
        link.network_time_ms()
    };
    if !link.online {
        radio.lost();
        return Err(Error::Io);
    }
    result
}

pub(crate) fn rssi() -> Option<i8> {
    let mut radio = RADIO.try_lock().ok()?;
    let link = radio.link.as_mut()?;
    let reading = link.signal_rssi();
    if !link.online {
        radio.lost();
        return None;
    }
    reading.ok().flatten()
}

pub(crate) fn scan(limit: usize) -> Result<(), Error> {
    let mut radio = RADIO.lock().map_err(|_| Error::Io)?;
    radio.networks.clear();
    let mut results = Vec::new();
    let link = radio.open()?;
    let status = link.command(b"AT+CWLAP", 15, |line| {
        collect_network(&mut results, line, limit)
    });
    if !online() {
        radio.power_down().map_err(|_| Error::Io)?;
    } else if status.is_err() || !link.online {
        radio.lost();
        return Err(Error::Io);
    }
    status?;
    for ap in &results {
        if let Some(report) = Report::wifi_entry(&ap.ssid, ap.rssi, ap.protected) {
            reports::radio(report);
        }
    }
    radio.networks = results;
    Ok(())
}

pub(crate) fn prefer_c5(ssid: &[u8], protected: bool) -> Result<bool, EspError> {
    let radio = RADIO.try_lock().map_err(|_| busy())?;
    Ok(radio
        .networks
        .iter()
        .any(|ap| ap.ssid == ssid && ap.protected == protected && ap.channel >= 36))
}

pub(crate) fn join(command: Vec<u8>, hostname: &str) -> Result<(), Error> {
    let mut radio = RADIO.lock().map_err(|_| Error::Io)?;
    let link = radio.open()?;
    match link.join_station(&command, hostname) {
        Ok(true) => {}
        Ok(false) => eprintln!("Wi-Fi modem rejected the station hostname."),
        Err(error) => {
            let _ = radio.power_down();
            return Err(error);
        }
    }
    // Older modem firmware may decline the optional query. An unsolicited
    // disconnect during the reply, however, really does end the association.
    let address = link.station_address().ok().flatten();
    if !link.online {
        let _ = radio.power_down();
        return Err(Error::Rejected);
    }
    radio.resume_command = Some(command);
    ONLINE.store(true, SeqCst);
    reports::status(
        Kind::Wifi,
        Phase::Connected,
        address
            .map(|address| address.to_string())
            .unwrap_or_default(),
    );
    Ok(())
}

pub(crate) fn disconnect() -> Result<(), EspError> {
    let mut radio = RADIO.lock().map_err(|_| busy())?;
    radio.resume_command = None;
    if let Some(link) = radio.link.as_mut() {
        // Cutting EN also ends the association if the modem stops answering.
        let _ = link.command(b"AT+CWQAP", 1, |_| {});
    }
    radio.power_down()?;
    reports::status(Kind::Wifi, Phase::Idle, "");
    Ok(())
}

pub(crate) fn prepare_sleep() -> Result<(), EspError> {
    RADIO.try_lock().map_err(|_| busy())?.power_down()
}

pub(crate) fn power_off() -> Result<(), EspError> {
    let mut radio = RADIO.try_lock().map_err(|_| busy())?;
    radio.resume_command = None;
    radio.networks.clear();
    radio.power_down()
}

pub(crate) fn take_resume_command() -> Result<Option<Vec<u8>>, EspError> {
    Ok(RADIO.try_lock().map_err(|_| busy())?.resume_command.take())
}
