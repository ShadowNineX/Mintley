use super::*;

#[test]
fn setup_requires_a_valid_unicast_address_and_formats_it_like_stock() {
    assert_eq!(
        format_mac([0x34, 0x0a, 0x9b, 0, 0x1d, 0xef]).as_deref(),
        Some("34:0A:9B:00:1D:EF")
    );
    assert_eq!(format_mac([0; 6]), None);
    assert_eq!(format_mac([0xff; 6]), None);
    assert!(format_mac([2, 0, 0, 0, 0, 1]).is_some());
}

#[test]
fn setup_reads_credentials_and_recognizes_an_unregistered_mac() {
    let link =
        parse(br#"{"status":200,"api_key":"test-device-key","friendly_id":"ABC123"}"#).unwrap();
    assert_eq!(link.friendly_id.as_deref(), Some("ABC123"));
    let mut record = Vec::new();
    link.encode(&mut record);
    let restored = DeviceLink::decode(&record).unwrap();
    assert!(restored.token == link.token);
    assert_eq!(restored.friendly_id, link.friendly_id);
    record.pop();
    assert!(DeviceLink::decode(&record).is_none());
    assert_eq!(link.token.as_c_str(), c"test-device-key");
    assert!(matches!(
        parse(br#"{"status":404}"#),
        Err(SetupError::UnknownDevice)
    ));
    assert!(matches!(
        parse(br#"{"status":200,"api_key":"bad key","friendly_id":"ABC123"}"#),
        Err(SetupError::Invalid)
    ));
}
