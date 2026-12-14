#![cfg_attr(target_arch = "wasm32", no_std)]

//! Test-only guest for tests/firmware/permission_matrix.py. A successful
//! operation sets its permission bit. Unexpected errors set a separate bit.
use mintley_sdk::{Permission, Response, Status};

const LOCAL: &[u8] = b"http://10.0.2.1:PORT_/sample";
const SENSOR: &[u8] = &[0xd2, 0xbb, 0xcc, 0xdd, 0xee, 0xff, 3, 0];

fn result(
    permission: Permission,
    response: Result<Response, Status>,
    valid: impl FnOnce(&[u8]) -> bool,
) -> i32 {
    let bit = i32::from(permission.bit());
    match response {
        Ok(response) if valid(response.payload()) => bit,
        Err(Status::Denied) => 0,
        _ => bit << 8,
    }
}

async fn app() -> i32 {
    use Permission::*;
    // Even an Internet grant cannot authorize the private test URL.
    let mut mask = result(Internet, mintley_sdk::internet(LOCAL).await, |_| false);
    mask |= result(LocalNetwork, mintley_sdk::local_network(LOCAL).await, |v| {
        v == b"sample"
    });
    mask |= result(
        Notifications,
        mintley_sdk::notifications(b"Fixture ready").await,
        <[u8]>::is_empty,
    );
    mask |= result(
        SharedStorage,
        mintley_sdk::shared_storage(b"documents\nsave sample\nreading").await,
        <[u8]>::is_empty,
    );
    mask |= result(Bluetooth, mintley_sdk::bluetooth(SENSOR).await, |v| {
        v == b"Mintley Test Sensor"
    });
    mask |= result(
        DeviceInformation,
        mintley_sdk::device_information(b"id").await,
        |v| v.len() == 32,
    );
    let mut service = [0; 21];
    service[5] = 1; // ongoing
    service[14..18].copy_from_slice(&30_000u32.to_le_bytes());
    mask |= result(
        BackgroundExecution,
        mintley_sdk::background_execution(&service).await,
        <[u8]>::is_empty,
    );
    let mut hold = [0; 8];
    hold[4..].copy_from_slice(&30_000u32.to_le_bytes());
    mask | result(
        PreventSleep,
        mintley_sdk::prevent_sleep(&hold).await,
        <[u8]>::is_empty,
    )
}

mintley_sdk::async_main!(app);

#[unsafe(no_mangle)]
pub extern "C" fn mintley_service(id: i32) -> i32 {
    i32::from(id != 0)
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
