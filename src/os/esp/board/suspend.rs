use crate::{
    drivers::{iqs323::Sensor, panel::Panel, wifi},
    os::services::radio::Radio,
};
use esp_idf_sys::{self as sys, EspError};

pub use crate::drivers::system::Wake;

/// Keep both radios off across consecutive display-only timer wakes.
#[derive(Default)]
pub(super) struct Standby {
    pub parked: bool,
    joining: Option<std::time::Instant>,
}

impl Standby {
    /// Keep a scheduled reconnect from briefly replacing a retained slide
    /// with the offline prompt. A missing AP cannot hold the device awake.
    pub(super) fn joining(&mut self) -> bool {
        if self
            .joining
            .is_some_and(|start| start.elapsed().as_secs() < 20)
            && !wifi::online()
        {
            return true;
        }
        self.joining = None;
        false
    }

    pub(super) fn resume_for_job(&mut self, player: &mut crate::trmnl::App) {
        self.resume(player);
        self.joining = Some(std::time::Instant::now());
    }

    pub(super) fn resume(&mut self, player: &mut crate::trmnl::App) {
        self.joining = None;
        if std::mem::take(&mut self.parked) {
            player.resumed();
            if let Err(error) = wifi::resume() {
                crate::report!("MINTLEY RADIO WIFI STATE error Resume failed ({error})");
            }
        }
    }

    pub(super) fn sleep(
        &mut self,
        sensor: &mut Sensor,
        panel: &mut Panel,
        radio: &mut Radio,
        ms: u64,
    ) -> Result<Wake, EspError> {
        let _idle = wifi::TRANSFERS
            .try_write()
            .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>())?;
        panel.power_down()?;
        if !self.parked {
            radio.prepare_sleep()?;
            self.parked = true;
        }
        sleep_armed(sensor, ms)
    }
}

fn sleep_armed(sensor: &mut Sensor, ms: u64) -> Result<Wake, EspError> {
    sensor.prepare_sleep()?;
    let result = crate::drivers::system::light_sleep(ms);
    sensor.resume()?;
    result
}
