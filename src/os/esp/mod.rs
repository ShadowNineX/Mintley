mod app_runtime;
mod services;
pub(crate) use services::network;
use services::storage;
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

pub use app_runtime::BundledApp;
#[cfg(feature = "trmnl-x")]
pub use board::run;
#[cfg(not(feature = "trmnl-x"))]
pub use emulator::run;
