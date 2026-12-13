use super::*;

#[test]
fn account_interval_round_trips_and_patch_changes_only_the_requested_field() {
    let body = br#"{"data":{"name":"Office","model_name":"TRMNL X","firmware_version":"0.1.0-mintley","wifi_band":"2.4","refresh_interval":900,"ota_enabled":true}}"#;
    let profile = DeviceInfo::from_response(body).unwrap();
    assert_eq!(profile.refresh_seconds, 900);
    assert_eq!(profile.firmware, "0.1.0-mintley");
    assert_eq!(DeviceInfo::from_report(&profile.to_report()), Some(profile));
    assert_eq!(refresh_patch(1800).unwrap(), r#"{"refresh_interval":1800}"#);
    assert_eq!(refresh_patch(299), None);
}
