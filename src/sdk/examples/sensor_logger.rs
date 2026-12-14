#![cfg_attr(target_arch = "wasm32", no_std)]

//! Sample for the synthetic sensor in `tests/firmware/sensor.py`.
//! It stores the most recent raw ATT value in Documents/sensorlog. Change
//! SENSOR to a user-selected device address and characteristic value handle.

const SENSOR: [u8; 8] = [0xd2, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 3, 0];
const READ: &[u8] = b"documents\nread sensorlog";
const SAVE_PREFIX: &[u8] = b"documents\nsave sensorlog\n";

async fn app() -> i32 {
    let saved = mintley_sdk::shared_storage(READ).await.ok();
    let has_sample = saved
        .as_ref()
        .is_some_and(|saved| saved.payload() != b"Waiting for sample");
    if !has_sample {
        // First setup writes a marker and obtains the two scoped grants.
        if mintley_sdk::shared_storage(b"documents\nsave sensorlog\nWaiting for sample")
            .await
            .is_err()
        {
            return 1;
        }
        if mintley_sdk::bluetooth(&SENSOR).await.is_err() {
            return 1;
        }
    }
    let mut request = [0u8; 21];
    request[0] = 0; // register service 0
    request[5] = 2; // scheduled
    request[6..10].copy_from_slice(&4000u32.to_le_bytes());
    request[10..14].copy_from_slice(&60000u32.to_le_bytes());
    request[14..18].copy_from_slice(&30000u32.to_le_bytes());
    let permissions =
        mintley_sdk::Permission::Bluetooth.bit() | mintley_sdk::Permission::SharedStorage.bit();
    request[18..20].copy_from_slice(&permissions.to_le_bytes());
    // Identical registrations are idempotent while running, and restore the
    // schedule after a reboot, stop, or another loss of in-memory state.
    let registered = mintley_sdk::background_execution(&request).await.is_ok();
    let body = saved
        .as_ref()
        .filter(|_| has_sample)
        .map_or("Waiting for sample", |saved| {
            core::str::from_utf8(saved.payload()).unwrap_or("Saved binary sample")
        });
    if mintley_sdk::show_page("Sensor log", body).is_ok() && registered {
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
    let Ok(value) = mintley_sdk::bluetooth(&SENSOR).await else {
        return 1;
    };
    let mut request = [0; mintley_sdk::MAX_PAYLOAD_BYTES];
    let Some(end) = SAVE_PREFIX.len().checked_add(value.payload().len()) else {
        return 1;
    };
    if end > request.len() {
        return 1;
    }
    request[..SAVE_PREFIX.len()].copy_from_slice(SAVE_PREFIX);
    request[SAVE_PREFIX.len()..end].copy_from_slice(value.payload());
    if mintley_sdk::shared_storage(&request[..end]).await.is_ok() {
        0
    } else {
        1
    }
}

/// # Safety
/// The host serializes service turns and preserves the ID until completion.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn mintley_service(id: i32) -> i32 {
    unsafe { mintley_sdk::run_async(|| service(id as u32)) }
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
