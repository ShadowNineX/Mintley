pub mod battery;
pub mod ble;
pub mod clock;
pub mod http;
pub mod nvs;
pub mod touchbar;
pub mod uart;
pub mod wifi;

use std::fmt;

pub use esp_idf_sys::EspError;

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
