mod app_runtime;
mod services;
mod storage;

#[cfg(feature = "trmnl-x")]
mod board;
#[cfg(not(feature = "trmnl-x"))]
mod emulator;
#[cfg(not(feature = "trmnl-x"))]
mod input;

pub use app_runtime::BundledApp;
#[cfg(feature = "trmnl-x")]
pub use board::run;
#[cfg(not(feature = "trmnl-x"))]
pub use emulator::run;
