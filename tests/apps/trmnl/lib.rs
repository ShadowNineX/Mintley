use super::*;

#[test]
fn reads_stock_schedule_shapes_and_does_not_apply_device_commands() {
    let response = br#"{"status":0,"image_url":"https://assets.example/frame.png","refresh_rate":"2700","reset_firmware":true,"update_firmware":true}"#;
    let display = Display::parse(response).unwrap();
    assert_eq!(display.refresh_seconds, 2700);
    assert_eq!(
        display.image_url.as_deref(),
        Some("https://assets.example/frame.png")
    );
    let response =
        br#"{"status":200,"image_url":"https://assets.example/frame.bmp","refresh_rate":30}"#;
    assert_eq!(Display::parse(response).unwrap().refresh_seconds, 30);
    assert_eq!(
        Display::parse(br#"{"status":202}"#),
        Err(DisplayError::Unlinked)
    );
    assert_eq!(
        Display::parse(br#"{"image_url":"http://assets.example/frame.png"}"#),
        Err(DisplayError::Invalid)
    );
}

#[test]
fn schedule_only_check_in_preserves_the_current_screen() {
    let response = br#"{"status":0,"image_url":"","refresh_rate":"2700","action":"sleep"}"#;
    let display = Display::parse(response).unwrap();
    assert_eq!(display.image_url, None);
    assert_eq!(display.refresh_seconds, 2700);
    assert_eq!(Display::parse(b"{}"), Err(DisplayError::Invalid));
}

#[test]
fn refreshes_on_the_service_deadline_and_backs_off_after_failure() {
    let mut schedule = Schedule::default();
    assert!(schedule.is_due(0));
    assert_eq!(schedule.updated(1000, 60), 61_000);
    assert!(!schedule.is_due(60_999));
    assert!(schedule.is_due(61_000));
    schedule.retry(61_000);
    assert!(!schedule.is_due(120_999));
    schedule.restore(180_000);
    assert!(schedule.is_due(180_000));
}
