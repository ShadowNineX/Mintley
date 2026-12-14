//! Portable hardware contracts and panel formats.
pub mod ble_scan;
pub mod display;

/// Elapsed time independent of network time corrections.
pub trait MonotonicClock {
    fn now_ms(&self) -> u64;
}
