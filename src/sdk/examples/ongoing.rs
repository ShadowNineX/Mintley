#![cfg_attr(target_arch = "wasm32", no_std)]

//! A bounded wake hold for an ongoing service and a second job that needs
//! consent for its first notification. Declare services 0 and 1 and permissions
//! BackgroundExecution, PreventSleep and Notifications.
use mintley_sdk::{Permission, background_execution, prevent_sleep};

async fn app() -> i32 {
    let mut registration = [0; 21];
    registration[5] = 1; // ongoing
    registration[14..18].copy_from_slice(&30_000u32.to_le_bytes());
    if background_execution(&registration).await.is_err() {
        return 1;
    }
    let mut hold = [0; 8];
    hold[4..].copy_from_slice(&15_000u32.to_le_bytes());
    if prevent_sleep(&hold).await.is_err() {
        return 2;
    }
    registration[1] = 1;
    registration[5] = 0; // short job
    registration[6..10].copy_from_slice(&4_000u32.to_le_bytes());
    registration[18..20].copy_from_slice(&Permission::Notifications.bit().to_le_bytes());
    if background_execution(&registration).await.is_err() {
        return 3;
    }
    i32::from(mintley_sdk::show_page("Services", "Wake hold requested").is_err())
}
mintley_sdk::async_main!(app);

async fn service(id: i32) -> i32 {
    match id {
        0 => 0,
        1 => i32::from(mintley_sdk::notifications(b"Job finished").await.is_err()),
        _ => 1,
    }
}

/// # Safety
/// The host must serialize turns and keep the service ID stable until completion.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mintley_service(id: i32) -> i32 {
    unsafe { mintley_sdk::run_async(|| service(id)) }
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
