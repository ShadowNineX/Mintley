pub(crate) mod network;
pub(super) mod radio;
pub(super) mod reboot;
pub(crate) mod sensor;
pub(super) mod shell;
pub(super) mod ssh;
pub(super) mod storage;
mod terminal;
pub(in crate::os) mod time;
pub(crate) mod trmnl_access;
#[cfg(feature = "trmnl-x")]
pub(super) mod usb_shell;

/// Read on Settings entry only. Sampling the FAT volume is more expensive
/// than reading the clock, and heap fluctuations should never wake the panel.
pub(super) fn resources() -> mintley::os::resources::Resources {
    use crate::drivers::resources;
    mintley::os::resources::Resources {
        ram: resources::internal_ram(),
        psram: resources::psram(),
        storage: storage::capacity(),
    }
}
