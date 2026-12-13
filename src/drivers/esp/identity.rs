use esp_idf_sys::{self as sys, EspError};

/// Match stock device_id.cpp even when the C5 is the only active radio.
/// Reading the S3 factory station address does not start Wi-Fi.
pub fn device_mac() -> Option<[u8; 6]> {
    let mut address = [0; 6];
    EspError::convert(unsafe {
        sys::esp_read_mac(address.as_mut_ptr(), sys::esp_mac_type_t_ESP_MAC_WIFI_STA)
    })
    .ok()?;
    Some(address)
}
