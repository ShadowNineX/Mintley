use super::*;
use Permission::*;

#[test]
fn settings_require_an_explicit_scope_and_replace_only_the_selected_grant() {
    let mut grants = Grants::new(
        [2; 32],
        SharedStorage.bit() | Bluetooth.bit() | DeviceInformation.bit() | Internet.bit(),
    );
    assert!(grants.change_setting(Internet, None, Some(Choice::Always)));
    for (permission, first, second) in [
        (SharedStorage, Scope::Documents, Scope::Downloads),
        (Bluetooth, Scope::Peer([1; 6]), Scope::Peer([2; 6])),
        (DeviceInformation, Scope::AppId, Scope::Battery),
    ] {
        assert!(!grants.change_setting(permission, None, Some(Choice::Always)));
        assert!(grants.change_setting(permission, Some(first), Some(Choice::WhileOpen)));
        assert_eq!(grants.access(permission, first, true), Access::Allowed);
        assert_eq!(grants.access(permission, second, true), Access::Ask);
        let reviewed = grants.clone();
        for invalid in [Scope::App, Scope::Peer([0; 6])] {
            assert!(!grants.change_setting(permission, Some(invalid), Some(Choice::Always)));
        }
        assert!(!grants.change_setting(permission, Some(second), None));
        assert!(!grants.change_setting(permission, Some(second), Some(Choice::Back)));
        assert_eq!(grants, reviewed);
        assert!(grants.change_setting(permission, Some(second), Some(Choice::Always)));
        let mut bytes = Vec::new();
        grants.encode(&mut bytes);
        grants = Grants::decode(&bytes).unwrap();
        assert_eq!(grants.access(permission, second, true), Access::Allowed);
        assert_eq!(grants.access(permission, first, true), Access::Ask);
        assert!(grants.change_setting(permission, None, Some(Choice::Deny)));
        assert_eq!(grants.access(permission, second, true), Access::Denied);
        assert!(grants.change_setting(permission, None, None));
        assert_eq!(grants.access(permission, second, true), Access::Ask);
        assert_eq!(grants.access(Internet, Scope::App, true), Access::Allowed);
    }
    assert!(!grants.change_setting(Notifications, None, Some(Choice::Always)));
    assert!(!grants.change_setting(SharedStorage, Some(Scope::Battery), Some(Choice::Always)));
}

#[test]
fn unasked_service_resources_require_an_authorized_background_owner() {
    let mut grants = Grants::new([2; 32], BackgroundExecution.bit() | Notifications.bit());
    assert!(!grants.can_request_in_service(Notifications.bit()));
    grants.choose(BackgroundExecution, Scope::App, Choice::Always);
    assert!(grants.can_request_in_service(Notifications.bit()));
    assert!(!grants.can_request_in_service(Internet.bit()));
    assert_eq!(
        grants.access(Notifications, Scope::App, false),
        Access::Deferred
    );
    for choice in [Choice::Deny, Choice::WhileOpen] {
        grants.choose(Notifications, Scope::App, choice);
        assert!(!grants.can_request_in_service(Notifications.bit()));
    }
}

#[test]
fn prompts_roundtrip_without_crossing_owners_or_resource_boundaries() {
    for permission in Permission::ALL {
        let scope = match permission {
            Bluetooth => Scope::Peer([1, 2, 3, 4, 5, 6]),
            DeviceInformation => Scope::TrmnlCloud,
            other => Scope::for_permission(other),
        };
        let prompt = Prompt {
            token: 42,
            app: AppId::Trmnl,
            permission,
            scope,
        };
        assert_eq!(Prompt::decode(&prompt.to_string()), Some(prompt));
        assert!(prompt.description().contains("TRMNL"));
        assert!(Prompt::decode(&format!("{prompt} invalid")).is_none());
    }
    for line in [
        "0 a 1",
        "1 a 8",
        "1 a 4",
        "1 a 0 2",
        "1 ../a 3",
        "1 a 5 5",
        "1 trmnl 5 1",
        "1 trmnl 5 2",
    ] {
        assert!(Prompt::decode(&format!("MINTLEY PERMISSION {line}")).is_none());
    }
}

#[test]
fn each_permission_needs_its_own_declared_and_persisted_decision() {
    for p in Permission::ALL {
        let s = if p == Bluetooth {
            Scope::Peer([1; 6])
        } else {
            Scope::for_permission(p)
        };
        let mut grants = Grants::new([1; 32], 0);
        assert_eq!(grants.access(p, s, true), Access::Denied);
        assert!(!grants.choose(p, s, Choice::Always));
        grants.reconcile([1; 32], 0xff);
        assert_eq!(grants.access(p, s, true), Access::Ask);
        assert_eq!(grants.access(p, s, false), Access::Deferred);
        assert!(!grants.choose(p, s, Choice::Back));
        assert_eq!(grants.decision(p), None);
        for choice in [Choice::WhileOpen, Choice::Always, Choice::Deny] {
            assert!(grants.choose(p, s, choice));
            let mut bytes = vec![];
            grants.encode(&mut bytes);
            grants = Grants::decode(&bytes).unwrap();
            assert_eq!(grants.decision(p), Some(choice));
            assert_eq!(
                grants.access(p, s, true),
                if choice == Choice::Deny {
                    Access::Denied
                } else {
                    Access::Allowed
                }
            );
            if choice != Choice::Always {
                assert_eq!(grants.access(p, s, false), Access::Denied);
            }
            bytes.pop();
            assert!(Grants::decode(&bytes).is_none());
        }
    }
}

#[test]
fn background_consent_does_not_authorize_another_device_or_folder() {
    let mut grants = Grants::new([1; 32], 0xff);
    let peer = Scope::Peer([3; 6]);
    grants.choose(Bluetooth, peer, Choice::Always);
    assert_eq!(grants.access(Bluetooth, peer, false), Access::Deferred);
    grants.choose(BackgroundExecution, Scope::App, Choice::Always);
    grants.choose(SharedStorage, Scope::Documents, Choice::Always);
    assert_eq!(grants.access(Bluetooth, peer, false), Access::Allowed);
    assert_eq!(
        grants.access(Bluetooth, Scope::Peer([2; 6]), false),
        Access::Deferred
    );
    assert_eq!(
        grants.access(SharedStorage, Scope::Downloads, true),
        Access::Ask
    );
    assert_eq!(
        grants.access(SharedStorage, Scope::Documents, false),
        Access::Allowed
    );
    grants.choose(BackgroundExecution, Scope::App, Choice::Deny);
    assert_eq!(
        grants.access(SharedStorage, Scope::Documents, false),
        Access::Denied
    );
    assert_eq!(
        grants.access(SharedStorage, Scope::Documents, true),
        Access::Allowed
    );
}

#[test]
fn changed_or_removed_access_never_resurrects() {
    let mut grants = Grants::new([1; 32], 0xff);
    grants.choose(Internet, Scope::App, Choice::Always);
    grants.choose(LocalNetwork, Scope::App, Choice::Deny);
    grants.reconcile([1; 32], LocalNetwork.bit());
    grants.reconcile([1; 32], 0xff);
    assert_eq!(grants.decision(Internet), None);
    assert_eq!(grants.decision(LocalNetwork), Some(Choice::Deny));
    grants.reconcile([2; 32], 0xff);
    assert_eq!(grants.decision(LocalNetwork), None);
}
