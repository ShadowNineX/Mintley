use super::*;

#[test]
fn built_in_entries_keep_their_system_identity() {
    assert!(AppId::SYSTEM.iter().all(|app| app.is_system()));
    assert!(!AppId::parse("clock").unwrap().is_system());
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
