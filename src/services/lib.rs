//! Platform-independent service implementations.
pub use mintley_core::apps;
pub mod access;
pub mod password;
use mintley_core as os;
#[path = "../drivers/battery.rs"]
pub mod battery;
#[path = "../drivers/iqs323.rs"]
pub mod iqs323;
#[path = "../drivers/modem.rs"]
pub mod modem;
pub mod network;
pub mod package;
pub mod shared;

pub mod slots;
pub mod workers;

#[cfg(test)]
#[path = "../../tests/services/temp.rs"]
mod temp;
