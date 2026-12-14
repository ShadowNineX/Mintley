use super::*;

#[test]
fn special_functions_are_whitelisted_one_shot_display_headers() {
    use special::Special;
    for (action, name) in
        Special::ALL
            .into_iter()
            .zip(["identify", "restart_playlist", "guest_mode", "send_to_me"])
    {
        let command = PlayerCommand::Special(action);
        assert_eq!(wire::encode_command(command), format!("^special {name}\n"));
        assert_eq!(wire::decode_command("special", name), Some(command));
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
fn player_commands_preserve_the_console_protocol() {
    let pairs = [
        (PlayerCommand::Open, "^o\n"),
        (PlayerCommand::Resume, "^resume\n"),
        (PlayerCommand::Next, "^n\n"),
        (PlayerCommand::Close, "^c\n"),
        (PlayerCommand::ReadSettings, "^i\n"),
        (PlayerCommand::Interval(900), "^interval 900\n"),
        (PlayerCommand::Source(Source::Custom), "^source custom\n"),
        (PlayerCommand::Fullscreen(true), "^fullscreen 1\n"),
        (PlayerCommand::Background(false), "^background 0\n"),
        (
            PlayerCommand::Rotate(Rotation::from_degrees(90).unwrap()),
            "^rotate 90\n",
        ),
        (PlayerCommand::Identity, "^identity\n"),
        (PlayerCommand::Pair, "^pair\n"),
    ];
    for (command, frame) in pairs {
        assert_eq!(wire::encode_command(command), frame);
        let payload = frame.strip_prefix('^').unwrap().trim_end();
        let (operation, args) = payload.split_once(' ').unwrap_or((payload, ""));
        assert_eq!(wire::decode_command(operation, args), Some(command));
    }
    assert_eq!(
        wire::encode_command(PlayerCommand::PauseForSettings),
        "^c\n^i\n"
    );
    assert_eq!(wire::decode_command("fullscreen", "true"), None);
    assert_eq!(wire::decode_command("rotate", "45"), None);
}

fn data_report(bytes: &[u8]) -> String {
    use std::fmt::Write as _;

    let mut line = String::from("MINTLEY TRMNL DATA ");
    for byte in bytes {
        write!(&mut line, "{byte:02x}").unwrap();
    }
    line.push_str("\r\n");
    line
}

#[test]
fn wire_reader_rejects_malformed_and_incomplete_images() {
    let mut reader = wire::Reader::default();
    assert!(reader.feed("MINTLEY READY").is_none());
    assert!(reader.feed("MINTLEY TRMNL IMAGE 0").is_none());
    assert!(
        reader
            .feed(&format!("MINTLEY TRMNL IMAGE {}", MAX_IMAGE_BYTES + 1))
            .is_none()
    );
    assert!(matches!(
        reader.feed("MINTLEY TRMNL END"),
        Some(PlayerUpdate::State(Status::Invalid))
    ));

    for (length, lines) in [
        (4, vec!["MINTLEY TRMNL DATA 00".to_owned()]),
        (
            2,
            vec![
                "MINTLEY TRMNL DATA 0".into(),
                "MINTLEY TRMNL DATA zz".into(),
            ],
        ),
        (
            wire::CHUNK_BYTES + 1,
            vec![data_report(&[0; wire::CHUNK_BYTES + 1])],
        ),
        (1, vec!["MINTLEY TRMNL DATA 0000".into()]),
        (2, vec!["MINTLEY TRMNL DATA 424d".into()]),
    ] {
        let header = format!("MINTLEY TRMNL IMAGE {length}");
        assert!(reader.feed(&header).is_none());
        for line in lines {
            assert!(reader.feed(&line).is_none());
        }
        assert!(matches!(
            reader.feed("MINTLEY TRMNL END"),
            Some(PlayerUpdate::State(Status::Invalid))
        ));
    }
}

#[test]
fn wire_reader_only_publishes_complete_frames_for_the_current_source() {
    let mut bytes = Vec::new();
    let mut png = png::Encoder::new(&mut bytes, 2, 1);
    png.set_color(png::ColorType::Grayscale);
    png.write_header()
        .unwrap()
        .write_image_data(&[0, 255])
        .unwrap();
    let start = format!("MINTLEY TRMNL IMAGE {}", bytes.len());
    let (a, b) = bytes.split_at(bytes.len() / 2);
    let a = data_report(a);
    let b = data_report(b);

    let mut reader = wire::Reader::default();
    for malformed in [
        "MINTLEY TRMNL IMAGE",
        "MINTLEY TRMNL IMAGE 0",
        "MINTLEY TRMNL DATA",
        "MINTLEY TRMNL DATA zz",
    ] {
        assert!(reader.feed(&start).is_none());
        assert!(reader.feed(&a).is_none());
        assert!(reader.feed(malformed).is_none());
        assert!(reader.feed(&b).is_none());
        assert!(matches!(
            reader.feed("MINTLEY TRMNL END"),
            Some(PlayerUpdate::State(Status::Invalid))
        ));
    }
    assert!(reader.feed(&start).is_none());
    assert!(reader.feed(&a).is_none());
    assert!(matches!(
        reader.feed("MINTLEY TRMNL PREFERENCES cloud 900 0"),
        Some(PlayerUpdate::Preferences {
            source: Source::Cloud,
            seconds: 900,
            fullscreen: false,
        })
    ));
    assert!(reader.feed(&b).is_none());
    assert!(matches!(
        reader.feed("MINTLEY TRMNL END"),
        Some(PlayerUpdate::State(Status::Invalid))
    ));

    assert!(reader.feed(&start).is_none());
    assert!(reader.feed(&a).is_none());
    assert!(reader.feed("MINTLEY READY").is_none());
    assert!(reader.feed("MINTLEY TRMNL OTHER Debug line").is_none());
    assert!(
        reader
            .feed("MINTLEY TRMNL PREFERENCES custom 0 0")
            .is_none()
    );
    assert!(matches!(
        reader.feed("MINTLEY TRMNL PREFERENCES cloud 1800 1"),
        Some(PlayerUpdate::Preferences {
            source: Source::Cloud,
            seconds: 1800,
            fullscreen: true,
        })
    ));
    assert!(reader.feed(&b).is_none());
    let Some(PlayerUpdate::Frame(frame)) = reader.feed("MINTLEY TRMNL END") else {
        panic!("expected decoded frame");
    };
    assert_eq!(frame.bitmap().gray(0, 0), 0);
    assert_eq!(frame.bitmap().gray(1, 0), 15);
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
fn current_screen_distinguishes_empty_history_from_failed_sync() {
    let response = br#"{"status":200,"refresh_rate":900,"image_url":"https://assets.example/github.png","filename":"github"}"#;
    let screen = Display::parse_current(response).unwrap().unwrap();
    assert_eq!(screen.refresh_seconds, 900);
    assert_eq!(
        screen.image_url.as_deref(),
        Some("https://assets.example/github.png")
    );
    assert_eq!(Display::parse_current(br#"{"status":404}"#), Ok(None));
    assert_eq!(
        Display::parse_current(br#"{"status":202}"#),
        Err(DisplayError::Unlinked)
    );
    for bad_response in [
        br#"{"status":500}"#.as_slice(),
        br#"{"status":200,"refresh_rate":900,"image_url":null}"#,
        br#"{"status":200,"image_url":"http://assets.example/github.png"}"#,
    ] {
        assert_eq!(
            Display::parse_current(bad_response),
            Err(DisplayError::Invalid)
        );
    }
}

#[test]
fn refreshes_on_the_service_deadline_and_backs_off_after_failure() {
    let mut schedule = Schedule::default();
    assert!(schedule.is_due(0));
    assert_eq!(schedule.updated(1000, 60), 61_000);
    assert!(!schedule.is_due(60_999));
    assert!(schedule.is_due(61_000));
    schedule.retry(61_000, Source::Local);
    assert!(!schedule.is_due(120_999));
    schedule.restore(180_000);
    assert!(schedule.is_due(180_000));
}

#[test]
fn cloud_entry_syncs_the_current_screen_and_keeps_a_future_deadline_for_the_same_slide() {
    let mut schedule = Schedule::default();
    schedule.restore_cloud(900_000);
    assert!(schedule.is_due(1000));
    assert_eq!(schedule.cloud_request(), CloudRequest::Current);
    assert_eq!(schedule.synchronized(2000, 900, true), 900_000);
    schedule.sync_on_entry(31_999);
    assert_eq!(schedule.deadline_ms(), 900_000);
    assert_eq!(schedule.cloud_request(), CloudRequest::Advance);
    schedule.sync_on_entry(32_000);
    assert_eq!(schedule.cloud_request(), CloudRequest::Current);
    assert_eq!(schedule.synchronized(33_000, 900, false), 933_000);
    assert!(!schedule.is_due(932_999));
    assert!(schedule.is_due(933_000));
    assert_eq!(schedule.cloud_request(), CloudRequest::Advance);
}

#[test]
fn cloud_failure_recovers_the_selected_slide_before_next_rotation() {
    let mut schedule = Schedule::default();
    schedule.updated(1000, 30);
    assert_eq!(schedule.cloud_request(), CloudRequest::Advance);
    schedule.retry(32_500, Source::Cloud);
    schedule.sync_on_entry(33_000);
    assert_eq!(schedule.wait_ms(33_000), 59_500);
    assert_eq!(schedule.cloud_request(), CloudRequest::Current);
    schedule.resume_retry();
    assert!(schedule.is_due(33_000));
    assert_eq!(schedule.cloud_request(), CloudRequest::Current);
    assert_eq!(schedule.synchronized(34_000, 30, true), 64_000);
    assert_eq!(schedule.cloud_request(), CloudRequest::Advance);
}

#[test]
fn pressing_next_overrides_a_pending_cloud_sync() {
    let mut schedule = Schedule::default();
    schedule.restore_cloud(0);
    assert_eq!(schedule.cloud_request(), CloudRequest::Current);
    schedule.restore(0);
    assert_eq!(schedule.cloud_request(), CloudRequest::Advance);
    assert!(schedule.is_due(0));
}
