//! Contracts for built-in apps and the shell. Platform handles, storage backends
//! and device drivers stay with the host. The Wasm SDK uses only the base API.

pub mod apps;
pub mod background;
pub mod builtin;
pub mod clock;
pub mod display;
pub mod focus;
pub mod hostname;
pub mod keyboard;
pub mod navigation;
pub mod preferences;
pub mod radio;
pub mod resources;
pub mod settings;
pub mod ssh;
pub mod status;
pub mod touch;
pub mod trmnl;
pub mod views;
