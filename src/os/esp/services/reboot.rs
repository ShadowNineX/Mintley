//! A shell worker requests a reset. Only the OS loop may perform one, after
//! the terminal has flushed its response and other transports have drained.
pub(in crate::os) use crate::drivers::system::restart;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::os) enum Mode {
    Normal,
    Bootloader,
}

static REQUEST: Mutex<Option<Mode>> = Mutex::new(None);

pub(in crate::os) fn pending() -> Option<Mode> {
    *REQUEST.lock().unwrap()
}

pub(super) fn request(mode: Mode) -> Result<(), &'static str> {
    #[cfg(not(feature = "trmnl-x"))]
    if mode == Mode::Bootloader {
        return Err("USB bootloader mode requires a physical TRMNL X.");
    }
    let mut slot = REQUEST.lock().unwrap();
    if slot.is_some() {
        return Err("Restart already requested.");
    }
    #[cfg(feature = "trmnl-x")]
    if crate::trmnl::WORK.try_lock().is_err()
        || crate::drivers::wifi::TRANSFERS.try_write().is_err()
    {
        return Err("A transfer is in progress. Try again when it finishes.");
    }
    *slot = Some(mode);
    Ok(())
}
