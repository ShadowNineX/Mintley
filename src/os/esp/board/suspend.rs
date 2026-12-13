use crate::{
    drivers::{iqs323::Sensor, panel::Panel, wifi},
    os::services::radio::Radio,
};
use esp_idf_sys::{self as sys, EspError};

pub enum Wake {
    Touch,
    Timer,
}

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
    let result = (|| {
        EspError::convert(unsafe { sys::esp_sleep_enable_timer_wakeup(ms * 1000) })?;
        EspError::convert(unsafe { sys::esp_light_sleep_start() })?;
        let source = unsafe { sys::esp_sleep_get_wakeup_cause() };
        Ok(
            if source == sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_TIMER {
                Wake::Timer
            } else {
                Wake::Touch
            },
        )
    })();
    unsafe {
        sys::esp_sleep_disable_wakeup_source(sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_TIMER);
        sys::esp_sleep_disable_wakeup_source(sys::esp_sleep_source_t_ESP_SLEEP_WAKEUP_GPIO);
    }
    sensor.resume()?;
    result
}
