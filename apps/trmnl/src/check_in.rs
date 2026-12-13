use std::ffi::{CStr, CString};

use mintley_core::background::ServiceContext;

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
mod tests {
    use super::*;
    use mintley_core::status::BatteryReading;

    #[test]
    fn reports_stock_measurements_in_volts_percent_and_dbm() {
        let context = ServiceContext {
            awake: true,
            wifi_online: true,
            wifi_rssi: Some(-58),
            battery: BatteryReading {
                percent: Some(74),
                millivolts: Some(3905),
            },
        };
        let readings = device_readings(context).collect::<Vec<_>>();
        let values = readings
            .iter()
            .map(|(name, value)| (*name, value.as_c_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            values,
            [
                (c"Battery-Voltage", c"3.905"),
                (c"Percent-Charged", c"74"),
                (c"RSSI", c"-58")
            ]
        );
        assert_eq!(device_readings(ServiceContext::default()).count(), 0);
    }
}
