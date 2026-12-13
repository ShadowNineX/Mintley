use crate::{
    drivers::{iqs323::Sensor, panel::Panel, wifi},
    os::services::radio::Radio,
};
use esp_idf_sys::{self as sys, EspError};

pub use crate::drivers::system::Wake;

pub(super) fn sleep(
    sensor: &mut Sensor,
    panel: &mut Panel,
    radio: &mut Radio,
    ms: u64,
) -> Result<Wake, EspError> {
    let _idle = wifi::TRANSFERS
        .try_write()
        .map_err(|_| EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>())?;
    panel.power_down()?;
    radio.prepare_sleep()?;
    let result = sleep_armed(sensor, ms);
    // Always release the wake sources and restore the link on rejected sleep.
    let link = wifi::resume();
    if let Err(error) = link {
        crate::report!("MINTLEY RADIO WIFI STATE error Resume failed ({error})");
    }
    result
}

fn sleep_armed(sensor: &mut Sensor, ms: u64) -> Result<Wake, EspError> {
    sensor.prepare_sleep()?;
    let result = crate::drivers::system::light_sleep(ms);
    sensor.resume()?;
    result
}
