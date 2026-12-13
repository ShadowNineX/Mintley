use super::*;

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
    assert_eq!(view.keys.len(), crate::os::keyboard::ROW_COUNT);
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
