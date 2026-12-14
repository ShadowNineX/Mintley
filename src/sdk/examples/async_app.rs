#![cfg_attr(target_arch = "wasm32", no_std)]

async fn app() -> i32 {
    match mintley_sdk::device_information(b"id").await {
        Ok(response) => {
            let mut text = [0; 64];
            let body = mintley_sdk::format_identifier(response.payload(), &mut text)
                .unwrap_or("Unavailable");
            if mintley_sdk::show_page("Device", body).is_ok() {
                0
            } else {
                1
            }
        }
        Err(_) => 1,
    }
}
mintley_sdk::async_main!(app);

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
