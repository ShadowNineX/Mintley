use super::*;
use mintley_api::native::{
    builtin::{BuiltinAction, BuiltinApp, BuiltinCommand, BuiltinReport, BuiltinView},
    hostname::Hostname,
    resources::Resources,
    settings::Update,
};

#[test]
fn wifi_ip_tracks_the_live_link_even_across_console_scans() {
    let mut settings = Settings::default();
    settings.open_wifi();
    let report = |s: &str| Report::from_line(&format!("MINTLEY RADIO WIFI {s}")).unwrap();
    settings.update(report("STATE connected 192.0.2.14"));
    assert!(settings.view().status.starts_with("IP address 192.0.2.14"));
    settings.update(report("STATE scanning"));
    settings.update(report("STATE connected"));
    assert_eq!(settings.wifi_address(), Some([192, 0, 2, 14].into()));
    for state in [
        "STATE connecting Reconnecting",
        "STATE connected 0.0.0.0",
        "STATE connected ESP32-C5",
        "STATE error Connection lost",
        "STATE idle",
        "POWER off",
    ] {
        settings.update(report("STATE connected 192.0.2.15"));
        settings.update(report(state));
        assert_eq!(settings.wifi_address(), None);
        assert!(!settings.view().status.contains("192.0.2."));
    }
    settings.update(report("STATE connected 192.0.2.16"));
    assert_eq!(settings.wifi_address(), None);
}

#[test]
fn power_switches_are_independent_and_wait_for_device_confirmation() {
    let mut settings = Settings::default();
    for (radio, tag, command) in [(Radio::Wifi, "WIFI", "wp"), (Radio::Ble, "BLE", "bp")] {
        settings.open();
        if radio == Radio::Ble {
            settings.move_focus(1);
        }
        settings.select();
        assert_eq!(settings.focus, SCAN);
        settings.move_focus(-1);
        assert_eq!(
            settings.select().unwrap().encode(),
            format!("!{command}:0\n")
        );
        assert!(settings.view().controls[1].checked);
        let report = |s: &str| Report::from_line(&format!("MINTLEY RADIO {tag} {s}")).unwrap();
        settings.update(report("POWER on Busy"));
        assert_eq!(settings.view().status, "Busy");
        settings.update(report("POWER off"));
        assert!(!settings.update(report("STATE connected")));
        assert_eq!(settings.actions(), vec![BACK, POWER]);
        assert!(!settings.view().controls[1].checked);
        assert_eq!(
            settings.select().unwrap().encode(),
            format!("!{command}:1\n")
        );
        settings.update(report("POWER on"));
        assert_eq!(settings.focus, SCAN);
        assert!(settings.view().controls[1].checked);
        settings.back();
    }
    settings.update(Report::Power(Radio::Ble, false, String::new()));
    assert_eq!(
        settings.radio_summaries(),
        ("Disconnected".into(), "Off".into())
    );
}

#[test]
fn secured_network_is_selected_and_connected_using_the_keyboard() {
    let mut settings = Settings::default();
    settings.open();
    assert!(settings.view().menu);
    assert_eq!(settings.view().controls[0].label.as_str(), "Wi-Fi");
    assert!(settings.select().is_none());
    assert!(!settings.view().menu);
    assert_eq!(settings.select().unwrap().encode(), "!ws\n");
    for line in [
        "MINTLEY RADIO WIFI RESET",
        "MINTLEY RADIO WIFI ITEM 4d696e746c65792d53696d -30 1",
        "MINTLEY RADIO WIFI STATE ready",
    ] {
        settings.update(Report::from_line(line).unwrap());
    }
    assert_eq!(settings.view().entries[0].label.as_str(), "Mintley-Sim");
    assert_eq!(settings.view().focus, FIRST_RESULT);
    assert_eq!(
        settings.select().unwrap().encode(),
        "!wk:4d696e746c65792d53696d\n"
    );
    assert!(settings.typing());
    assert_eq!(settings.move_group(1).unwrap().encode(), "!kr:1\n");
    assert_eq!(settings.select().unwrap().encode(), "!ks\n");
    assert_eq!(settings.type_char('a').unwrap().encode(), "!kt:61\n");
    settings.update(Report::from_line("MINTLEY KEYBOARD 12 lower 8 0 us").unwrap());
    assert_eq!(settings.view().mask.as_str(), "********");
    assert_eq!(settings.activate(53).unwrap().encode(), "!ka:53\n");
    settings.update(Report::from_line("MINTLEY KEYBOARD SUBMITTED").unwrap());
    assert!(!settings.typing());
    assert_eq!(settings.select().unwrap().encode(), "!wd\n");
    assert!(settings.back().is_none());
    assert!(settings.view().menu);
    settings.move_focus(1);
    assert!(settings.select().is_none());
    assert_eq!(settings.view().title.as_str(), "Bluetooth LE");
    assert!(settings.back().is_none());
    assert_eq!(settings.input(Input::Back), Navigation::Back);
}

#[test]
fn preview_uses_reported_layout_and_sends_exact_utf8_scalars() {
    let mut settings = Settings {
        password: Some(Password::new("6e".into(), "Network".into())),
        ..Settings::default()
    };
    assert!(settings.update(Report::from_line("MINTLEY KEYBOARD 54 lower 2 0 us").unwrap()));
    assert!(settings.update(Report::from_line("MINTLEY KEYBOARD LAYOUT ERROR").unwrap()));
    assert_eq!(
        settings.view().status.as_str(),
        "Couldn’t save keyboard layout"
    );

    assert!(settings.update(Report::from_line("MINTLEY KEYBOARD 54 upper 2 0 sv").unwrap()));
    let view = settings.view();
    assert_eq!(view.status.as_str(), "Network");
    assert_eq!(view.mask.as_str(), "**");
    assert_eq!(view.focus, 54);
    assert_eq!(view.keys.len(), mintley_api::native::keyboard::ROW_COUNT);
    assert_eq!(settings.type_char('ö').unwrap().encode(), "!kt:c3b6\n");
    assert_eq!(settings.type_char('🙂').unwrap().encode(), "!kt:f09f9982\n");
    assert!(settings.type_char('\n').is_none());
}

#[test]
fn ble_scan_response_merges_name_and_connectability() {
    let mut settings = Settings::default();
    settings.open();
    settings.activate(BLE);
    for line in [
        "MINTLEY RADIO BLE ITEM aabbccddeeff0 -40 1 -",
        "MINTLEY RADIO BLE ITEM aabbccddeeff0 -42 0 53656e736f72",
        "MINTLEY RADIO BLE STATE ready",
    ] {
        settings.update(Report::from_line(line).unwrap());
    }
    assert_eq!(settings.view().entries.len(), 1);
    assert_eq!(settings.view().entries[0].label.as_str(), "Sensor");
    assert_eq!(
        settings.activate(FIRST_RESULT).unwrap().encode(),
        "!bc:aabbccddeeff0\n"
    );
}

#[test]
fn wireless_result_navigation_crosses_pages_without_extra_rows() {
    for radio in [Radio::Wifi, Radio::Ble] {
        let mut settings = Settings::default();
        settings.activate(if radio == Radio::Wifi { WIFI } else { BLE });
        assert_eq!(
            settings.input(Input::Select),
            Navigation::Command(Command::Scan(radio))
        );
        assert!(!settings.update(Report::Reset(radio)));
        assert!(!settings.update(Report::Status(radio, Phase::Scanning, String::new())));
        for index in 0..14 {
            assert!(!settings.update(Report::Entry(
                radio,
                Item {
                    id: format!("{index:012x}0"),
                    name: format!("Result {index}"),
                    rssi: -30,
                    connectable: true,
                    protected: false,
                },
            )));
            let view = settings.view();
            assert!(view.entries.is_empty());
            assert!(view.page.is_empty());
            assert!(settings.connectable_ble_peers().next().is_none());
        }
        settings.input(Input::Page(1));
        assert_eq!(settings.page, 0);
        assert!(settings.update(Report::Status(radio, Phase::Ready, String::new())));
        let focused = |s: &Settings| {
            let view = s.view();
            assert!(!view.controls.iter().any(|row| row.label.ends_with(" page")));
            let row = view
                .entries
                .iter()
                .find(|row| row.action == view.focus)
                .unwrap();
            (view.page, row.label.clone())
        };
        assert_eq!(
            focused(&settings),
            ("Page 1 of 3".into(), "Result 0".into())
        );

        settings.input(Input::Move(5));
        assert_eq!(focused(&settings).1, "Result 5");
        settings.input(Input::Touch(Zone::Right));
        assert_eq!(
            focused(&settings),
            ("Page 2 of 3".into(), "Result 6".into())
        );
        settings.input(Input::Touch(Zone::Left));
        assert_eq!(
            focused(&settings),
            ("Page 1 of 3".into(), "Result 5".into())
        );

        settings.input(Input::Page(1));
        assert_eq!(
            focused(&settings),
            ("Page 2 of 3".into(), "Result 11".into())
        );
        settings.input(Input::Page(1));
        assert_eq!(
            focused(&settings),
            ("Page 3 of 3".into(), "Result 13".into())
        );
        settings.input(Input::Page(-1));
        assert_eq!(
            focused(&settings),
            ("Page 2 of 3".into(), "Result 7".into())
        );
        assert_eq!(
            settings.input(Input::Select),
            Navigation::Command(Command::Connect(radio, format!("{:012x}0", 7)))
        );
    }
}

#[test]
fn bluetooth_broadcast_only_results_can_be_browsed_but_not_connected() {
    let mut settings = Settings::default();
    settings.activate(BLE);
    assert_eq!(
        settings.input(Input::Select),
        Navigation::Command(Command::Scan(Radio::Ble))
    );
    for i in 0..8 {
        let label = if i == 7 { "426561636f6e" } else { "-" };
        let line = format!("MINTLEY RADIO BLE ITEM aabbcc0000{i:02x}1 -40 0 {label}");
        assert!(!settings.update(Report::from_line(&line).unwrap()));
    }
    assert!(settings.update(Report::Status(Radio::Ble, Phase::Ready, String::new())));
    assert_eq!(settings.focus, FIRST_RESULT);
    let view = settings.view();
    assert_eq!(view.entries[0].label, "Unnamed device");
    assert_eq!(view.entries[0].detail, "…000000 · Broadcast only / -40 dBm");
    assert!(view.entries[0].enabled);
    assert_eq!(settings.input(Input::Select), Navigation::None);
    assert!(settings.ble.phase == Phase::Ready);
    assert_eq!(settings.connectable_ble_peers().count(), 0);
    settings.input(Input::Move(7));
    let view = settings.view();
    assert_eq!(view.page, "Page 2 of 2");
    assert_eq!(view.entries[1].label, "Beacon");
    assert_eq!(view.focus, view.entries[1].action);
    assert_eq!(settings.input(Input::Select), Navigation::None);
    assert!(settings.ble.selected_name.is_none());
}

#[test]
fn bluetooth_pairing_actions_are_explicit_and_unavailable_during_scan() {
    let mut settings = Settings::default();
    settings.activate(BLE);
    settings.input(Input::Move(1));
    assert_eq!(settings.focus, PAIR);
    assert_eq!(settings.input(Input::Select), Navigation::PairDevice);
    settings.input(Input::Move(1));
    assert_eq!(settings.focus, FORGET_PAIRINGS);
    assert_eq!(settings.input(Input::Select), Navigation::ForgetPairings);
    settings.input(Input::Move(-2));
    settings.input(Input::Select);
    assert!(!settings.actions().contains(&PAIR));
    assert!(!settings.actions().contains(&FORGET_PAIRINGS));
    assert_eq!(settings.view().status, "Scanning…");
    let row = Report::from_line("MINTLEY RADIO BLE ITEM aabbccddeeff0 -42 1 -").unwrap();
    assert!(!settings.update(row));
    assert!(settings.update(Report::Status(
        Radio::Ble,
        Phase::Error,
        "Scan failed".into()
    )));
    assert!(settings.view().entries.is_empty());
    assert!(settings.view().status.contains("Scan failed"));
    assert!(settings.actions().contains(&PAIR));
    assert!(settings.actions().contains(&FORGET_PAIRINGS));
    settings.update(Report::Status(Radio::Ble, Phase::Connected, String::new()));
    assert!(!settings.actions().contains(&PAIR));
    assert!(!settings.actions().contains(&FORGET_PAIRINGS));
}

#[test]
fn saved_wifi_can_be_forgotten_only_after_confirmation_even_with_power_off() {
    let mut settings = Settings::default();
    settings.open();
    settings.input(Input::Select);
    let saved = |value| Report::from_line(&format!("MINTLEY RADIO WIFI SAVED {value}")).unwrap();
    assert!(!settings.actions().contains(&FORGET));
    settings.update(saved(1));
    settings.update(Report::Power(Radio::Wifi, false, String::new()));
    settings.input(Input::Move(1));
    assert_eq!(settings.focus, FORGET);
    assert_eq!(settings.input(Input::Select), Navigation::None);
    assert!(settings.confirm_forget);
    settings.input(Input::Move(-1));
    assert!(!settings.confirm_forget);
    settings.input(Input::Move(1));
    assert_eq!(settings.input(Input::Select), Navigation::None);
    assert_eq!(
        settings.input(Input::Select),
        Navigation::Command(Command::ForgetWifi)
    );
    assert_eq!(Command::ForgetWifi.encode(), "!wf\n");
    settings.update(saved(0));
    assert!(!settings.actions().contains(&FORGET));
    assert_eq!(settings.focus, POWER);
}

#[test]
fn time_format_requests_a_change_without_optimistically_updating() {
    for flash_mode in [false, true] {
        let mut settings = Settings {
            flash_mode,
            navigation_hidden: true,
            ..Settings::default()
        };
        let rows = settings.menu_controls();
        let index = rows
            .iter()
            .position(|row| row.action == TIME_FORMAT)
            .unwrap();
        assert_eq!(index, if flash_mode { 11 } else { 10 });
        assert_eq!(rows.last().unwrap().action, BACK);
        assert_eq!(rows[index].label, "Time format");
        assert_eq!(rows[index].detail, "24-hour");
        assert!(rows[index].enabled);

        settings.focus = TIME_FORMAT;
        assert_eq!(
            settings.view().status,
            if flash_mode {
                "Page 2 of 3"
            } else {
                "Page 2 of 2"
            }
        );
        settings.focus = BACK;
        assert_eq!(
            settings.view().status,
            if flash_mode {
                "Page 3 of 3"
            } else {
                "Page 2 of 2"
            }
        );
        settings.focus = TIME_FORMAT;
        assert_eq!(
            settings.input(Input::Select),
            Navigation::SetTwelveHour(true)
        );
        assert!(!settings.twelve_hour);
        assert!(settings.navigation_hidden);
        assert_eq!(
            settings
                .view()
                .controls
                .iter()
                .find(|row| row.action == TIME_FORMAT)
                .unwrap()
                .detail,
            "24-hour"
        );
        settings.twelve_hour = true;
        assert_eq!(
            settings.input(Input::Touch(Zone::Center)),
            Navigation::SetTwelveHour(false)
        );
        assert!(settings.twelve_hour);
        assert_eq!(
            settings
                .view()
                .controls
                .iter()
                .find(|row| row.action == TIME_FORMAT)
                .unwrap()
                .detail,
            "12-hour"
        );
    }
}

#[test]
fn hostname_row_displays_the_saved_value_and_opens_the_editor() {
    let mut settings = Settings::default();
    assert_eq!(settings.hostname, "Mintley");
    settings.hostname = "Desk Display".into();
    settings.focus = HOSTNAME;
    let view = settings.view();
    let row = &view.controls[view.controls.len() - 2];
    assert_eq!(row.label, "Hostname");
    assert_eq!(row.detail, "Desk Display");
    assert_eq!(settings.input(Input::Select), Navigation::Hostname);
}

#[test]
fn builtin_back_waits_for_the_keyboard_close_report() {
    let mut settings = Settings::default();
    assert!(settings.is_overlay());
    assert!(settings.navigation_uses_steps());
    settings.open_wifi();
    assert!(matches!(
        BuiltinApp::view(&settings, "Back"),
        BuiltinView::Settings(view)
            if view.controls.iter().any(|row| row.action == BACK && row.label == "Back to Settings")
    ));
    assert!(matches!(
        BuiltinApp::view(&settings, "Back to app"),
        BuiltinView::Settings(view)
            if view.controls.iter().any(|row| row.action == BACK && row.label == "Back to app")
    ));
    assert!(matches!(
        BuiltinApp::input(&mut settings, Input::Select),
        BuiltinAction::Command(BuiltinCommand::Settings(Navigation::Command(
            Command::Scan(Radio::Wifi)
        )))
    ));
    for line in [
        "MINTLEY RADIO WIFI RESET",
        "MINTLEY RADIO WIFI ITEM 6e -30 1",
        "MINTLEY RADIO WIFI STATE ready",
    ] {
        settings.report(BuiltinReport::Settings(Update::Radio(
            Report::from_line(line).unwrap(),
        )));
    }
    assert!(matches!(
        BuiltinApp::input(&mut settings, Input::Select),
        BuiltinAction::Command(BuiltinCommand::Settings(Navigation::Command(Command::OpenKeyboard(id))))
            if id == "6e"
    ));
    assert!(BuiltinApp::typing(&settings));
    assert!(matches!(
        BuiltinApp::view(&settings, "Back to app"),
        BuiltinView::Settings(view) if view.keyboard && view.controls.is_empty()
    ));
    assert!(matches!(
        BuiltinApp::back(&mut settings),
        BuiltinAction::Command(BuiltinCommand::Settings(Navigation::Command(
            Command::CloseKeyboard
        )))
    ));
    assert!(BuiltinApp::typing(&settings));
    assert!(settings.report(BuiltinReport::Settings(Update::Radio(
        Report::KeyboardClosed
    ))));
    assert!(!settings.report(BuiltinReport::Settings(Update::Radio(
        Report::KeyboardClosed
    ))));
    assert!(!BuiltinApp::typing(&settings));
    assert!(matches!(
        BuiltinApp::back(&mut settings),
        BuiltinAction::Changed
    ));
    assert!(settings.at_root());
    assert!(matches!(
        BuiltinApp::back(&mut settings),
        BuiltinAction::Close
    ));
}

#[test]
fn builtin_updates_detect_changes_in_acknowledged_settings() {
    let mut settings = Settings::default();
    let updates: &[fn() -> Update] = &[
        || Update::Available(false),
        || Update::EnableFlashMode,
        || Update::NavigationHidden(true),
        || Update::TwelveHour(true),
        || Update::Hostname(Hostname::parse("Desk Display").unwrap()),
        || Update::StartupLabel("TRMNL".into()),
        || Update::Ssh(ssh::State::On),
        || Update::Resources(Resources::default()),
    ];
    for update in updates {
        assert!(settings.report(BuiltinReport::Settings(update())));
        assert!(!settings.report(BuiltinReport::Settings(update())));
    }
    assert!(!settings.report(BuiltinReport::Text("unrelated")));
    assert!(!settings.available());
    assert!(settings.flash_mode && settings.navigation_hidden && settings.twelve_hour);
    assert_eq!(settings.hostname, "Desk Display");
    assert_eq!(settings.startup_label, "TRMNL");
    assert_eq!(settings.ssh_state, ssh::State::On);
    assert_eq!(settings.resources, Some(Resources::default()));
}
