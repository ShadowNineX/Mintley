#![cfg_attr(target_arch = "wasm32", no_std)]

use mintley_sdk::{local_time, show_page};

#[unsafe(no_mangle)]
pub extern "C" fn mintley_main() -> i32 {
    let result = if let Some(minute) = local_time() {
        let digits = time_digits(minute);
        match core::str::from_utf8(&digits) {
            Ok(time) => show_page(time, "Local time"),
            Err(_) => return 1,
        }
    } else {
        show_page("Clock", "Waiting for the system clock")
    };
    i32::from(result.is_err())
}

fn time_digits(minute: u16) -> [u8; 5] {
    let hour = (minute / 60) as u8;
    let minute = (minute % 60) as u8;
    [
        b'0' + hour / 10,
        b'0' + hour % 10,
        b':',
        b'0' + minute / 10,
        b'0' + minute % 10,
    ]
}

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    core::arch::wasm32::unreachable()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_the_local_day_in_twenty_four_hour_time() {
        assert_eq!(&time_digits(0), b"00:00");
        assert_eq!(&time_digits(9 * 60 + 5), b"09:05");
        assert_eq!(&time_digits(1439), b"23:59");
    }
}
