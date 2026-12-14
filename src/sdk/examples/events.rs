#![cfg_attr(target_arch = "wasm32", no_std)]

use mintley_sdk::{PENDING, Permission, RequestId, poll, show_page, submit};

static mut REQUEST: Option<RequestId> = None;

#[unsafe(no_mangle)]
pub extern "C" fn mintley_main() -> i32 {
    // Mintley serializes turns for an instance.
    unsafe {
        let id = match REQUEST {
            Some(id) => id,
            None => match submit(Permission::DeviceInformation, b"id") {
                Ok(id) => {
                    REQUEST = Some(id);
                    return PENDING;
                }
                Err(_) => return 1,
            },
        };
        let Some(response) = poll(id) else {
            return PENDING;
        };
        REQUEST = None;
        if response.status != mintley_sdk::Status::Success {
            return 2;
        }
        let mut text = [0; 64];
        let body =
            mintley_sdk::format_identifier(response.payload(), &mut text).unwrap_or("Unavailable");
        if show_page("Device", body).is_ok() {
            0
        } else {
            1
        }
    }
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
