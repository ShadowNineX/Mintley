mod app_runtime;
mod services;
use services::storage;
pub(crate) use services::{network, trmnl_access};
pub(crate) use storage::Preferences;

#[cfg(feature = "trmnl-x")]
mod board;
#[cfg(not(feature = "trmnl-x"))]
mod emulator;
#[cfg(not(feature = "trmnl-x"))]
mod input;
#[cfg(not(feature = "trmnl-x"))]
#[path = "../../simulator/packages.rs"]
mod packages;

#[cfg(feature = "trmnl-x")]
pub use board::run;
#[cfg(not(feature = "trmnl-x"))]
pub use emulator::run;
