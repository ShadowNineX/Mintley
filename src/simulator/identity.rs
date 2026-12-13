//! The emulated ESP keeps its BYOD identity in its own virtual flash.
use crate::os::Preferences;

pub fn device_mac() -> Option<[u8; 6]> {
    let store = Preferences::open("mintley_trmnl").ok()?;
    let key = "virtual_mac";
    if let Some(address) = store.key(key).get().ok()? {
        return Some(address);
    }
    let mut address = [0u8; 6];
    unsafe { esp_idf_sys::esp_fill_random(address.as_mut_ptr().cast(), address.len()) };
    address[0] = (address[0] & !1) | 2;
    store.key(key).set(address).ok()
}
