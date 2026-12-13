//! The emulated ESP keeps its BYOD identity in its own virtual flash.
use crate::drivers::nvs::Nvs;

pub fn device_mac() -> Option<[u8; 6]> {
    let store = Nvs::open(c"mintley_trmnl").ok()?;
    let key = c"virtual_mac";
    let mut address = [0; 6];
    match store.read_blob(key, &mut address).ok()? {
        Some(6) => Some(address),
        Some(_) => None,
        None => {
            unsafe { esp_idf_sys::esp_fill_random(address.as_mut_ptr().cast(), address.len()) };
            address[0] = (address[0] & !1) | 2;
            store.write_blob(key, &address).ok()?;
            Some(address)
        }
    }
}
