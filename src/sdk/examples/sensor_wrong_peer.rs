#![cfg_attr(target_arch = "wasm32", no_std)]

async fn app() -> i32 {
    match mintley_sdk::bluetooth(&[0xd2, 0xbb, 0xcc, 0xdd, 0xee, 0xfe, 3, 0]).await {
        Ok(_) => 0,
        Err(_) => 1,
    }
}
mintley_sdk::async_main!(app);

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
