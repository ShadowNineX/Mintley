use super::*;
use mintley_api::native::status::BatteryReading;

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
