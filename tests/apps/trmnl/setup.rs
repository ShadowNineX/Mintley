use super::*;

#[test]
fn setup_reads_credentials_and_recognizes_an_unregistered_mac() {
    let link =
        parse(br#"{"status":200,"api_key":"test-device-key","friendly_id":"ABC123"}"#).unwrap();
    assert_eq!(link.friendly_id.as_deref(), Some("ABC123"));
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
