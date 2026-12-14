use std::ffi::{CStr, CString};

use mintley_api::native::background::ServiceContext;

/// Optional stock display-check-in headers. Missing readings are omitted.
pub fn device_readings(state: ServiceContext) -> impl Iterator<Item = (&'static CStr, CString)> {
    let battery = state.battery;
    [
        (
            c"Battery-Voltage",
            battery
                .millivolts
                .filter(|value| (2_000..=5_000).contains(value))
                .map(|mv| format!("{}.{:03}", mv / 1_000, mv % 1_000)),
        ),
        (
            c"Percent-Charged",
            battery
                .percent
                .filter(|value| *value <= 100)
                .map(|pct| pct.to_string()),
        ),
        (
            c"RSSI",
            state
                .wifi_rssi
                .filter(|value| state.wifi_online && *value < 0)
                .map(|rssi| rssi.to_string()),
        ),
    ]
    .into_iter()
    .filter_map(|(name, value)| Some((name, CString::new(value?).ok()?)))
}

#[cfg(test)]
#[path = "../../../tests/apps/trmnl/check_in.rs"]
mod tests;
