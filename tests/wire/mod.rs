use super::{
    CHORD_CODES, Chord, ChordGesture, DeviceStatus, Event, Gesture, Report, View, decode_event,
    decode_report, encode_event,
};

#[test]
fn status_reports_keep_wifi_strength() {
    for (online, rssi, wire) in [
        (false, Some(-55), "MINTLEY STATUS 0 100 0"),
        (true, Some(-90), "MINTLEY STATUS 0 100 1"),
        (true, Some(-72), "MINTLEY STATUS 0 100 2"),
        (true, Some(-51), "MINTLEY STATUS 0 100 3"),
        (true, Some(-81), "MINTLEY STATUS 0 100 1"),
        (true, Some(-80), "MINTLEY STATUS 0 100 2"),
        (true, Some(-68), "MINTLEY STATUS 0 100 2"),
        (true, Some(-67), "MINTLEY STATUS 0 100 3"),
        (true, None, "MINTLEY STATUS 0 100 -1"),
        (true, Some(0), "MINTLEY STATUS 0 100 -1"),
        (true, Some(-127), "MINTLEY STATUS 0 100 -1"),
        (true, Some(1), "MINTLEY STATUS 0 100 -1"),
    ] {
        let report = Report::Status(DeviceStatus::at(0, 0, Some(100), online).with_wifi_rssi(rssi));
        assert_eq!(std::format!("{report}"), wire);
        assert_eq!(decode_report(wire), Some(report));
    }
    assert_eq!(decode_report("MINTLEY STATUS 0 100 0 2"), None);
    assert_eq!(decode_report("MINTLEY STATUS 0 100 4"), None);
    assert_eq!(decode_report("MINTLEY STATUS 0 100 -2"), None);
}

#[test]
fn serial_input_preserves_all_gestures() {
    for byte in b"123ABCabc<>[](){}s".iter().chain(CHORD_CODES).copied() {
        assert_eq!(decode_event(byte).and_then(encode_event), Some(byte));
    }
    assert_eq!(encode_event(Event::Tick), None);
    assert_eq!(decode_event(b'\n'), None);
}

#[test]
fn chord_codes_preserve_each_combination_and_action() {
    for chord in Chord::ALL {
        for kind in ChordGesture::ALL {
            let event = Event::Touch(Gesture::Chord(chord, kind));
            assert_eq!(decode_event(encode_event(event).unwrap()), Some(event));
        }
    }
    assert_eq!(
        decode_report("MINTLEY CHORD L"),
        Some(Report::Chord(Chord::BothEnds, ChordGesture::Hold))
    );
}

#[test]
fn wide_swipe_codes_preserve_direction_and_span() {
    for (byte, gesture) in [
        (b'(', Gesture::SwipeLeftTwoZones),
        (b')', Gesture::SwipeRightTwoZones),
        (b'{', Gesture::SwipeLeftThreeZones),
        (b'}', Gesture::SwipeRightThreeZones),
    ] {
        let event = Event::Touch(gesture);
        assert_eq!(decode_event(byte), Some(event));
        assert_eq!(encode_event(event), Some(byte));
    }
}

#[test]
fn only_valid_frame_and_power_reports_are_decoded() {
    assert_eq!(
        decode_report("MINTLEY FRAME RUNNING 24\r\n"),
        Some(Report::Frame(View::Running(24)))
    );
    assert_eq!(
        decode_report("MINTLEY POWER ASLEEP"),
        Some(Report::Power { asleep: true })
    );
    assert_eq!(decode_report("MINTLEY FRAME PAUSED 0"), None);
    assert_eq!(decode_report("ESP-IDF v5.5.2"), None);
}

#[test]
fn resources_require_three_valid_capacity_pairs() {
    let valid = "MINTLEY RESOURCES 154 320 0 0 120 400";
    let report = decode_report(valid).unwrap();
    assert_eq!(std::format!("{report}"), valid);
    for line in [
        "MINTLEY RESOURCES 154 320 0 0 120",
        "MINTLEY RESOURCES 154 320 0 0 401 400",
        "MINTLEY RESOURCES 154 320 0 0 120 400 1",
    ] {
        assert_eq!(decode_report(line), None);
    }
}
#[test]
fn local_calendar_day_round_trips_with_time() {
    let status = Report::Status(DeviceStatus::at(1_735_689_600_000, -60, Some(80), false));
    assert_eq!(decode_report(&status.to_string()), Some(status));
    assert!(decode_report("MINTLEY STATUS 1440 80 0 day=20000").is_none());
    assert!(decode_report("MINTLEY STATUS 120 80 0 day=4294967295").is_none());
}
