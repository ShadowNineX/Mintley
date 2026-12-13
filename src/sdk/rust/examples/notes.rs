#![cfg_attr(target_arch = "wasm32", no_std)]

use mintley_sdk::{show_page, toast};

#[unsafe(no_mangle)]
pub extern "C" fn mintley_main() -> i32 {
    if show_page(
        "Notes",
        "Ready to work offline.\nUse the touchbar to return Home.",
    )
    .is_err()
    {
        return 1;
    }
    let _ = toast("Notes ready");
    0
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}
