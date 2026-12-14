#![cfg_attr(target_arch = "wasm32", no_std)]

// Register service 0 as one short run, due in four seconds. The package must
// declare service bit 0, background execution, and notifications.
async fn app() -> i32 {
    if mintley_sdk::notifications(b"Service setup").await.is_err() {
        return 1;
    }
    let mut payload = [0u8; 21];
    payload[0] = 0; // register
    payload[1..5].copy_from_slice(&0u32.to_le_bytes());
    payload[5] = 0; // short
    payload[6..10].copy_from_slice(&4000u32.to_le_bytes());
    payload[14..18].copy_from_slice(&30000u32.to_le_bytes());
    payload[18..20].copy_from_slice(&mintley_sdk::Permission::Notifications.bit().to_le_bytes());
    if mintley_sdk::background_execution(&payload).await.is_ok() {
        0
    } else {
        1
    }
}
mintley_sdk::async_main!(app);

async fn service(id: u32) -> i32 {
    if id != 0 {
        return 1;
    }
    if mintley_sdk::notifications(b"Service ran").await.is_ok() {
        0
    } else {
        1
    }
}

/// # Safety
/// The host must serialize turns and keep the service ID stable until completion.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mintley_service(id: i32) -> i32 {
    // The host serializes service turns per Wasm instance.
    unsafe { mintley_sdk::run_async(|| service(id as u32)) }
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
