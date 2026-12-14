#![cfg_attr(target_arch = "wasm32", no_std)]

use mintley_sdk::{PENDING, RequestId, poll, submit};

mod internet_fixture;

static mut REQUEST: Option<RequestId> = None;
static mut INDEX: usize = 0;
static mut RESULT: i32 = 0;

#[unsafe(no_mangle)]
pub extern "C" fn mintley_main() -> i32 {
    // Mintley serializes turns for an instance.
    unsafe {
        while let Some(&(permission, url)) = internet_fixture::REQUESTS.get(INDEX) {
            if let Some(id) = REQUEST {
                let Some(response) = poll(id) else {
                    return PENDING;
                };
                REQUEST = None;
                RESULT |= internet_fixture::result(INDEX, response.status, response.payload());
            } else {
                match submit(permission, url) {
                    Ok(id) => {
                        REQUEST = Some(id);
                        return PENDING;
                    }
                    Err(status) => RESULT |= internet_fixture::result(INDEX, status, &[]),
                }
            }
            INDEX += 1;
        }
        RESULT
    }
}
