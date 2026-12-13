//! ESP-IDF calls for the system clock, reset, and wake sources.
use esp_idf_sys as sys;
#[cfg(feature = "trmnl-x")]
use sys::EspError;

pub fn restart() -> ! {
    unsafe { sys::esp_restart() }
}

pub fn calendar(seconds: i64) -> Option<sys::tm> {
    let seconds = sys::time_t::try_from(seconds).ok()?;
    let mut result = std::mem::MaybeUninit::uninit();
    // gmtime_r writes only the caller's buffer. Avoid a process-wide TZ
    // change while the shell and user apps run on other FreeRTOS tasks.
    if unsafe { sys::gmtime_r(&seconds, result.as_mut_ptr()) }.is_null() {
        return None;
    }
    Some(unsafe { result.assume_init() })
}

#[cfg(feature = "trmnl-x")]
pub fn set_time(ms: u64) -> std::io::Result<()> {
    let time = sys::timeval {
        tv_sec: (ms / 1000) as _,
        tv_usec: ((ms % 1000) * 1000) as _,
    };
    if unsafe { sys::settimeofday(&time, core::ptr::null()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(())
}

#[cfg(feature = "trmnl-x")]
pub enum Wake {
    Touch,
    Timer,
}

#[cfg(feature = "trmnl-x")]
pub fn light_sleep(ms: u64) -> Result<Wake, EspError> {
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

    result
}
