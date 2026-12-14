use super::*;
use crate::os::apps::{Report as AppReport, UserAppId};
use mintley_api::native::radio::{Item, Radio, Report};

fn choose(app: AppId, permission: Permission) -> Session {
    let mut session = Session::default();
    if let AppId::User(id) = app {
        session.app(AppReport::CatalogStart(1));
        session.app(AppReport::CatalogEntry(id));
        session.app(AppReport::CatalogEnd);
    }
    session.layer = Layer::Access;
    session.access.page = Page::Choice(app, permission);
    session.access.permissions_focus = 1;
    session.access.summary = Some(Summary {
        app,
        token: 17,
        declared: permission.bit(),
        denied: 0,
        while_open: 0,
        always: 0,
        running: false,
        scopes: [Scope::App; 8],
    });
    session
}

fn enter_picker(session: &mut Session) {
    session.access_view();
    assert_eq!(session.access_input(Input::Move(-1)), Effect::None);
    session.access_view();
    assert_eq!(session.access_input(Input::Select), Effect::None);
    session.access_view();
}

fn choose_resource(session: &mut Session, index: usize) {
    for _ in 0..index {
        assert_eq!(session.access_input(Input::Move(1)), Effect::None);
    }
    session.access_view();
    assert_eq!(session.access_input(Input::Select), Effect::None);
}

fn activate_choice(session: &mut Session, index: usize) -> Effect {
    for _ in 0..index {
        assert_eq!(session.access_input(Input::Move(1)), Effect::None);
    }
    // Selecting a resource alone is never enough to grant it.
    assert_eq!(session.access_input(Input::Select), Effect::None);
    session.access_view();
    session.access_input(Input::Select)
}

fn peer(id: &str, name: &str, connectable: bool) -> Report {
    Report::Entry(
        Radio::Ble,
        Item {
            id: id.into(),
            name: name.into(),
            rssi: -50,
            connectable,
            protected: false,
        },
    )
}

#[test]
fn folder_and_reading_require_an_explicit_fresh_choice() {
    for (permission, index, scope, choice_row, choice) in [
        (
            Permission::SharedStorage,
            2,
            Scope::Downloads,
            4,
            Choice::Always,
        ),
        (
            Permission::DeviceInformation,
            2,
            Scope::Battery,
            3,
            Choice::WhileOpen,
        ),
        (
            Permission::SharedStorage,
            1,
            Scope::Documents,
            2,
            Choice::Deny,
        ),
    ] {
        let mut session = choose(AppId::User(UserAppId::parse("notes").unwrap()), permission);
        enter_picker(&mut session);
        choose_resource(&mut session, index);
        let view = session.access_view();
        assert!(view.status.contains(&scope.label()));
        assert_eq!(
            activate_choice(&mut session, choice_row),
            Effect::ChangeScopedAccess(17, permission, scope, choice)
        );
    }
}

#[test]
fn cancel_and_reset_never_reuse_the_staged_scope() {
    let mut session = choose(AppId::Trmnl, Permission::SharedStorage);
    enter_picker(&mut session);
    choose_resource(&mut session, 2);
    assert_eq!(session.access_input(Input::Back), Effect::None);
    assert!(session.access.staged.is_none());
    // Re-enter the permission after cancelling and select Ask.
    session.access_view();
    assert_eq!(session.access_input(Input::Select), Effect::None);
    session.access_view();
    assert_eq!(session.access_input(Input::Move(1)), Effect::None);
    session.access_view();
    assert_eq!(
        session.access_input(Input::Select),
        Effect::ChangeAccess(17, Permission::SharedStorage, None)
    );
}

#[test]
fn bluetooth_uses_valid_current_connectable_scan_entries_only() {
    let mut session = choose(AppId::Trmnl, Permission::Bluetooth);
    session.radio(peer("0000000000000", "zero", true));
    session.radio(peer("0011223344554", "bad type", true));
    session.radio(peer("0011223344550", "offline", false));
    enter_picker(&mut session);
    assert!(session.access.peers.is_empty());
    assert!(session.access_view().status.contains("Bluetooth LE"));
    assert_eq!(session.access_input(Input::Back), Effect::None);
    session.radio(Report::Reset(Radio::Ble));
    session.radio(peer("a1b2c3d4e5f60", "Sensor", true));
    session.access_view();
    assert_eq!(session.access_input(Input::Select), Effect::None);
    session.access_view();
    choose_resource(&mut session, 1);
    let scope = Scope::Peer([0xa1, 0xb2, 0xc3, 0xd4, 0xe5, 0xf6]);
    assert!(session.access_view().status.contains(&scope.label()));
    assert_eq!(
        activate_choice(&mut session, 4),
        Effect::ChangeScopedAccess(17, Permission::Bluetooth, scope, Choice::Always)
    );
}

#[test]
fn bluetooth_scan_changes_and_ambiguous_types_cannot_grant_stale_peers() {
    let mut session = choose(AppId::Trmnl, Permission::Bluetooth);
    session.radio(peer("a1b2c3d4e5f60", "Sensor", true));
    enter_picker(&mut session);
    session.radio(peer("1122334455660", "Other", true));
    choose_resource(&mut session, 1);
    assert!(session.access.staged.is_none());
    assert!(session.access_view().status.contains("changed"));
    choose_resource(&mut session, 1);
    assert!(session.access.staged.is_some());
    session.radio(Report::Reset(Radio::Ble));
    assert_eq!(activate_choice(&mut session, 4), Effect::None);
    assert!(session.access.staged.is_none());

    let mut ambiguous = choose(AppId::Trmnl, Permission::Bluetooth);
    ambiguous.radio(peer("a1b2c3d4e5f60", "A", true));
    ambiguous.radio(peer("a1b2c3d4e5f61", "B", true));
    enter_picker(&mut ambiguous);
    assert!(ambiguous.access.peers.is_empty());
}

#[test]
fn removing_or_replacing_catalog_owner_clears_the_staged_selection() {
    let id = UserAppId::parse("notes").unwrap();
    let mut session = choose(AppId::User(id), Permission::SharedStorage);
    enter_picker(&mut session);
    choose_resource(&mut session, 1);
    session.app(AppReport::CatalogStart(0));
    session.app(AppReport::CatalogEnd);
    assert!(session.access.staged.is_none());
    session.access_view();
    assert_eq!(session.access_input(Input::Select), Effect::None);
}

#[test]
fn trmnl_only_offers_cloud_sharing_and_names_the_information_before_consent() {
    let mut session = choose(AppId::Trmnl, Permission::DeviceInformation);
    enter_picker(&mut session);
    assert_eq!(session.access_view().entries.len(), 1);
    choose_resource(&mut session, 1);
    let status = session.access_view().status;
    for detail in [
        "MAC address",
        "battery level",
        "voltage",
        "Wi-Fi signal",
        "TRMNL Cloud",
    ] {
        assert!(status.contains(detail));
    }
    assert_eq!(
        activate_choice(&mut session, 3),
        Effect::ChangeScopedAccess(
            17,
            Permission::DeviceInformation,
            Scope::TrmnlCloud,
            Choice::WhileOpen
        )
    );
}
