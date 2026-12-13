pub mod battery;
pub mod ble;
#[cfg(not(feature = "trmnl-x"))]
pub mod clock;
pub mod http;
#[cfg(feature = "trmnl-x")]
pub(crate) mod i2c;
#[cfg(feature = "trmnl-x")]
pub mod identity;
#[cfg(not(feature = "trmnl-x"))]
#[path = "../../simulator/identity.rs"]
pub mod identity;
#[cfg(feature = "trmnl-x")]
pub mod iqs323;
#[cfg(feature = "trmnl-x")]
pub mod modem;
pub mod nvs;
#[cfg(feature = "trmnl-x")]
pub mod panel;
pub mod reports;
pub mod resources;
pub mod system;
#[cfg(feature = "trmnl-x")]
pub(crate) mod time_sync;
#[cfg(not(feature = "trmnl-x"))]
pub mod touchbar;
#[cfg(not(feature = "trmnl-x"))]
pub mod uart;
#[cfg(feature = "trmnl-x")]
pub mod usb;
pub mod volume;
pub mod wifi;

use std::fmt;

/// The emulator forwards service reports over its console. The physical board
/// consumes them on the UI task, never on the C5's UART.
#[cfg(not(feature = "trmnl-x"))]
#[macro_export]
macro_rules! report {
    ($fmt:literal $(, $($arg:tt)*)?) => {{
        if $fmt.starts_with("MINTLEY RADIO ") {
            let line = ::std::format!($fmt $(, $($arg)*)?);
            ::std::println!("{}", line);
            $crate::drivers::reports::send(line);
        } else {
            ::std::println!($fmt $(, $($arg)*)?);
        }
    }};
}

#[cfg(feature = "trmnl-x")]
#[macro_export]
macro_rules! report {
    ($($arg:tt)*) => { $crate::drivers::reports::send(::std::format!($($arg)*)) };
}

struct Hex<'a>(&'a [u8]);

impl fmt::Display for Hex<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return out.write_str("-");
        }
        for byte in self.0 {
            write!(out, "{byte:02x}")?;
        }
        Ok(())
    }
}
