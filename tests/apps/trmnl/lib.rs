use super::*;

#[test]
fn special_functions_are_whitelisted_one_shot_display_headers() {
    use special::Special;
    for (action, name) in
        Special::ALL
            .into_iter()
            .zip(["identify", "restart_playlist", "guest_mode", "send_to_me"])
    {
        assert_eq!(action.command(), format!("^special {name}\n"));
        assert_eq!(Special::parse(name), Some(action));
        assert_eq!(action.header().0, c"special_function");
        assert_eq!(action.header().1.to_bytes(), name.as_bytes());
    }
    for name in [
        "",
        "true",
        "sleep",
        "reset_firmware",
        "identify\r\nOther: data",
    ] {
        assert!(Special::parse(name).is_none());
    }
}

#[test]
fn only_the_action_field_requests_identification_on_a_cloud_check_in() {
    let reply = Display::parse(br#"{"special_function":"identify","refresh_rate":30,"image_url":"https://assets.example/current.png"}"#).unwrap();
    assert_eq!(reply.action, None);
    assert!(reply.image_url.is_some());
    let json = br#"{"action":"identify","refresh_rate":60}"#;
    assert_eq!(
        Display::parse(json).unwrap().action,
        Some(Special::Identify)
    );
    assert_eq!(
        Display::parse_for(json, Source::Custom, None)
            .unwrap()
            .action,
        None
    );
    assert!(Display::parse_for(json, Source::Custom, Some(Special::Identify)).is_err());
    let image =
        br#"{"action":"identify","image_url":"https://assets.example/id.png","refresh_rate":300}"#;
    for requested in [None, Some(Special::Identify), Some(Special::GuestMode)] {
        let reply = Display::parse_for(image, Source::Cloud, requested).unwrap();
        assert_eq!(reply.action, Some(Special::Identify));
        assert!(reply.image_url.is_some());
        assert_eq!(reply.refresh_seconds, 300);
    }
}

#[test]
fn cloud_actions_require_matching_acknowledgements_and_never_resend_email() {
    let ack = br#"{"status":200,"action":"send_to_me","image_url":null,"refresh_rate":null}"#;
    let reply = Display::parse_for(ack, Source::Cloud, Some(Special::SendToMe)).unwrap();
    assert_eq!(reply.action, Some(Special::SendToMe));
    assert!(reply.image_url.is_none());
    assert!(Display::parse(ack).is_err());
    for action in Special::ALL {
        let wrong = br#"{"status":200,"action":"wrong","refresh_rate":120}"#;
        assert!(Display::parse_for(wrong, Source::Cloud, Some(action)).is_err());
    }
    for action in [Special::RestartPlaylist, Special::GuestMode] {
        let json = format!(
            r#"{{"action":"{}","refresh_rate":1200,"image_url":"https://assets.example/guest.png"}}"#,
            action.header().1.to_string_lossy()
        );
        let reply = Display::parse_for(json.as_bytes(), Source::Cloud, Some(action)).unwrap();
        assert_eq!(reply.action, Some(action));
        assert_eq!(reply.refresh_seconds, 1200);
    }
}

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

#[test]
fn a_cloud_launch_rechecks_a_persisted_slide_but_quick_reopens_do_not_skip_slides() {
    let mut schedule = Schedule::default();
    schedule.restore(900_000);
    schedule.launch_cloud(1000);
    assert!(schedule.is_due(1000));
    let deadline = schedule.updated(2000, 900);
    schedule.launch_cloud(31_999);
    assert_eq!(schedule.deadline_ms(), deadline);
    schedule.launch_cloud(32_000);
    assert!(schedule.is_due(32_000));
    schedule.retry(32_500);
    schedule.launch_cloud(33_000);
    assert_eq!(schedule.wait_ms(33_000), 59_500);
    schedule.launch_cloud(500);
    assert!(schedule.is_due(500));
}
