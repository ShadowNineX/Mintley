use crate::{
    drivers::{iqs323::Sensor, panel::Panel, wifi},
    os::services::radio::Radio,
    reports,
};
use esp_idf_sys::{self as sys, EspError};
use mintley::os::radio::{Phase, Radio as Kind};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

use super::touch::Reader;

pub use crate::drivers::system::Wake;

const RECONNECT_LIMIT: Duration = Duration::from_secs(20);

/// Keep both radios off across consecutive display-only timer wakes.
#[derive(Default)]
pub(super) struct Standby {
    pub parked: bool,
    joining: Option<Instant>,
}

impl Standby {
    /// Keep the retained screen and network jobs waiting during association.
    /// A missing access point can only delay work for the reconnect limit.
    pub(super) fn joining(&mut self) -> bool {
        if self
            .joining
            .is_some_and(|start| start.elapsed() < RECONNECT_LIMIT)
            && wifi::connecting()
            && !wifi::online()
        {
            return true;
        }
        self.joining = None;
        false
    }

    pub(super) fn resume(&mut self, player: &mut crate::trmnl::App) {
        if !std::mem::take(&mut self.parked) {
            return;
        }
        player.resumed();
        self.joining = match wifi::resume() {
            Ok(()) => wifi::connecting().then(Instant::now),
            Err(error) => {
                reports::status(Kind::Wifi, Phase::Error, format!("Resume failed ({error})"));
                None
            }
        };
    }

    pub(super) fn sleep(
        &mut self,
        input: &Mutex<Reader>,
        panel: &mut Panel,
        ui: &mut mintley::ui::Panel,
        radio: &mut Radio,
        ms: u64,
    ) -> Result<Option<Wake>, EspError> {
        let start = Instant::now();
        let _idle = wifi::TRANSFERS
            .try_write()
            .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>())?;
        // A permitted sensor read can resume BLE while Wi-Fi stays parked.
        radio.park_ble()?;
        if !self.parked {
            wifi::prepare_sleep()?;
            self.joining = None;
            self.parked = true;
        }
        // Keep sampling touch while the indicator is being transferred.
        // Display-only timer wakes keep the same moon and parked radios.
        ui.standby(panel, true)?;
        panel.power_down()?;
        let mut reader = input.lock().unwrap();
        if !reader.events.is_empty() || !reader.stream.idle() {
            return Ok(None);
        }
        let remaining = ms.saturating_sub(start.elapsed().as_millis() as u64);
        if remaining == 0 {
            return Ok(Some(Wake::Timer));
        }
        let wake = sleep_armed(&mut reader.sensor, remaining)?;
        if matches!(wake, Wake::Touch) {
            reader.stream.wait_for_release();
        }
        Ok(Some(wake))
    }
}

fn sleep_armed(sensor: &mut Sensor, ms: u64) -> Result<Wake, EspError> {
    sensor.prepare_sleep()?;
    let result = crate::drivers::system::light_sleep(ms);
    sensor.resume()?;
    result
}
