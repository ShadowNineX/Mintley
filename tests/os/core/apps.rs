use super::*;

#[test]
fn built_in_entries_keep_their_system_identity() {
    assert!(AppId::SYSTEM.iter().all(|app| app.is_system()));
    assert_eq!(AppId::parse("clock"), Some(AppId::Clock));
    assert!(UserAppId::parse("clock").is_none());
    assert_eq!(decode_command("run clock"), None);
    assert_eq!(
        decode_command("uninstall settings"),
        Some(Command::Uninstall(AppId::Settings))
    );
    assert_eq!(
        decode_report("MINTLEY APP REJECTED protected"),
        Some(Report::Rejected(Failure::Protected))
    );
}

#[test]
fn app_commands_and_catalog_require_valid_ids() {
    let notes = UserAppId::parse("notes").unwrap();
    assert_eq!(decode_command("begin 64"), None);
    assert_eq!(decode_command("run"), None);
    assert_eq!(
        decode_command("begin notes 64"),
        Some(Command::Begin(notes, 64))
    );
    assert_eq!(decode_command("run notes"), Some(Command::Run(notes)));
    for unsafe_id in ["../notes", ".", "a/b", "settings", "Notes", "notes-"] {
        assert!(UserAppId::parse(unsafe_id).is_none());
    }
    assert_eq!(
        decode_report("MINTLEY APP CATALOG 12"),
        Some(Report::CatalogStart(12))
    );
    assert_eq!(
        decode_report("MINTLEY APP ENTRY notes"),
        Some(Report::CatalogEntry(notes))
    );
    assert_eq!(decode_report("MINTLEY APP END"), Some(Report::CatalogEnd));
    assert_eq!(decode_report("MINTLEY APP ENTRY settings"), None);
}

#[test]
fn guest_wire_records_preserve_the_launch_and_report() {
    let id = UserAppId::parse("notes").unwrap();
    let launch = GuestLaunch::new(id, u64::MAX).unwrap();
    assert_eq!(
        decode_command(&format!("launch {launch}")),
        Some(Command::Launch(launch))
    );
    assert_eq!(decode_command("launch notes"), None);
    assert_eq!(decode_command("launch notes 0"), None);

    let report = GuestReport::Result(0);
    let line = format!("MINTLEY GUEST {launch} {report}");
    let (owner, payload) = decode_guest_record(&line).unwrap();
    assert_eq!(owner, launch);
    assert_eq!(
        GuestReport::from_report(decode_report(payload).unwrap()),
        Some(report)
    );
    assert_eq!(
        decode_guest_record("MINTLEY GUEST notes 0 MINTLEY APP RESULT 0"),
        None
    );
    assert_eq!(GuestReport::from_report(Report::Installed), None);
}
