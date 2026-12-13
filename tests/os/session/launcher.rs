use super::*;

#[test]
fn pages_through_a_catalog_and_keeps_the_selected_app_after_changes() {
    let mut launcher = Launcher::default();
    launcher.update(Report::CatalogStart(15));
    for index in 0..15 {
        launcher.update(Report::CatalogEntry(
            UserAppId::parse(&format!("app-{index:02}")).unwrap(),
        ));
    }
    launcher.update(Report::CatalogEnd);
    assert_eq!(launcher.page(), (0, 3));
    assert_eq!(launcher.app_entries().len(), 6);
    launcher.move_page(1);
    let selected = launcher.focused_app();
    assert_eq!(launcher.page(), (1, 3));
    launcher.update(Report::CatalogStart(2));
    launcher.update(Report::CatalogEntry(
        UserAppId::parse(selected.id()).unwrap(),
    ));
    launcher.update(Report::CatalogEntry(
        UserAppId::parse("another-app").unwrap(),
    ));
    assert_eq!(launcher.page(), (1, 3));
    launcher.update(Report::CatalogEnd);
    assert_eq!(launcher.focused_app(), selected);
    assert_eq!(launcher.page(), (0, 1));
}
