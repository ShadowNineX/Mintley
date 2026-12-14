#![cfg_attr(target_arch = "wasm32", no_std)]

// Synthetic Bumble test sensor address and its GAP Device Name value handle.
async fn app() -> i32 {
    match mintley_sdk::bluetooth(&[0xd2, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 3, 0]).await {
        Ok(response) if response.payload() == b"Mintley Test Sensor" => 0,
        _ => 1,
    }
}
mintley_sdk::async_main!(app);

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
