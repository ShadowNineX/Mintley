use esp_idf_sys as sys;
use mintley::os::resources::Capacity;
use std::ffi::CStr;

fn heap(kind: u32) -> Capacity {
    let caps = kind | sys::MALLOC_CAP_8BIT;
    // Query disjoint heaps. The generic 8-bit heap can also contain PSRAM.
    let total = unsafe { sys::heap_caps_get_total_size(caps) };
    let free = unsafe { sys::heap_caps_get_free_size(caps) };
    Capacity {
        free: free as u64,
        total: total as u64,
    }
}

pub fn internal_ram() -> Capacity {
    heap(sys::MALLOC_CAP_INTERNAL)
}

pub fn psram() -> Capacity {
    heap(sys::MALLOC_CAP_SPIRAM)
}

/// Low-water marks since boot, sampled only on a trusted emulator request.
#[cfg(not(feature = "trmnl-x"))]
pub fn minimum_free() -> (usize, usize) {
    let minimum =
        |kind| unsafe { sys::heap_caps_get_minimum_free_size(kind | sys::MALLOC_CAP_8BIT) };
    (
        minimum(sys::MALLOC_CAP_INTERNAL),
        minimum(sys::MALLOC_CAP_SPIRAM),
    )
}

pub fn storage(mount: &CStr) -> Capacity {
    let mut capacity = Capacity::default();
    let result =
        unsafe { sys::esp_vfs_fat_info(mount.as_ptr(), &mut capacity.total, &mut capacity.free) };
    if result == sys::ESP_OK as i32 {
        capacity
    } else {
        Capacity::default()
    }
}
