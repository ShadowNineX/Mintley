//! Both radios run their own IP stack. Only the connected one can reach SNTP.
use super::{modem, system, wifi};
use esp_idf_sys as sys;
use std::{thread, time::Duration};

/// Called on a worker. No modem lock or Wi-Fi lease is held between samples.
pub fn synchronize() -> bool {
    if !wifi::online() {
        return false;
    }
    if modem::online() {
        return sync_modem();
    }
    // ESP-IDF marshals its SNTP calls to the TCP/IP task. Keep the server
    // string alive for that task. The S3 sets system time on receipt.
    unsafe {
        sys::esp_sntp_setoperatingmode(sys::esp_sntp_operatingmode_t_ESP_SNTP_OPMODE_POLL);
        sys::esp_sntp_setservername(0, c"pool.ntp.org".as_ptr());
        sys::sntp_set_sync_status(sys::sntp_sync_status_t_SNTP_SYNC_STATUS_RESET);
        sys::esp_sntp_init();
    }
    let mut synced = false;
    for _ in 0..60 {
        thread::sleep(Duration::from_millis(250));
        if !wifi::online() || modem::online() {
            break;
        }
        if unsafe { sys::sntp_get_sync_status() }
            == sys::sntp_sync_status_t_SNTP_SYNC_STATUS_COMPLETED
        {
            synced = true;
            break;
        }
    }
    unsafe { sys::esp_sntp_stop() };
    synced
}

fn sync_modem() -> bool {
    let mut started = false;
    for _ in 0..16 {
        if !modem::online() {
            break;
        }
        if let Ok(_active) = wifi::TRANSFERS.try_read() {
            match modem::time_command(!started) {
                Ok(Some(ms)) => return system::set_time(ms).is_ok(),
                Ok(None) => started = true,
                Err(mintley::drivers::modem::Error::Io) => {} // busy with a transfer
                Err(_) => break,
            }
        }
        thread::sleep(Duration::from_secs(1));
    }
    false
}
