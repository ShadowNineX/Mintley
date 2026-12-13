#![no_std]

//! Build Mintley apps for `wasm32-unknown-unknown`. Mintley owns the display.

pub mod abi;
pub use abi::{MAX_BODY_BYTES, MAX_TITLE_BYTES, MAX_TOAST_BYTES, SubmitError};

#[cfg(target_arch = "wasm32")]
#[link(wasm_import_module = "mintley")]
unsafe extern "C" {
    fn show(title: *const u8, title_len: u32, body: *const u8, body_len: u32) -> i32;
    fn notify(message: *const u8, len: u32) -> i32;
    fn local_minutes() -> i32;
}

/// Read minutes since local midnight. A foreground page that reads this value
/// is refreshed at the next minute while the device is awake.
pub fn local_time() -> Option<u16> {
    #[cfg(target_arch = "wasm32")]
    {
        let minute = unsafe { local_minutes() };
        (0..1440).contains(&minute).then_some(minute as u16)
    }
    #[cfg(not(target_arch = "wasm32"))]
    None
}

/// Submit a text page. Mintley places the page and its system navigation.
pub fn show_page(title: &str, body: &str) -> Result<(), SubmitError> {
    if title.trim().is_empty() || title.len() > MAX_TITLE_BYTES || body.len() > MAX_BODY_BYTES {
        return Err(SubmitError::InvalidContent);
    }
    #[cfg(target_arch = "wasm32")]
    {
        // The host borrows the slices for this call and validates both ranges.
        SubmitError::from_status(unsafe {
            show(
                title.as_ptr(),
                title.len() as u32,
                body.as_ptr(),
                body.len() as u32,
            )
        })
    }
    #[cfg(not(target_arch = "wasm32"))]
    Err(SubmitError::Unsupported)
}

/// Ask Mintley to show one short toast when this app completes.
pub fn toast(message: &str) -> Result<(), SubmitError> {
    if message.trim().is_empty() || message.len() > MAX_TOAST_BYTES {
        return Err(SubmitError::InvalidContent);
    }
    #[cfg(target_arch = "wasm32")]
    {
        SubmitError::from_status(unsafe { notify(message.as_ptr(), message.len() as u32) })
    }
    #[cfg(not(target_arch = "wasm32"))]
    Err(SubmitError::Unsupported)
}
