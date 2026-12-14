use super::*;

#[test]
fn builtin_lifecycle_preserves_player_controls() {
    let mut player = Trmnl::default();
    assert_eq!(player.id(), AppId::Trmnl);
    assert!(player.handles_connectivity());
    assert!(player.clean_on_enter());
    assert!(matches!(
        player.open(),
        Some(BuiltinCommand::Trmnl(PlayerCommand::Open))
    ));
    assert!(matches!(
        player.input(Shortcut::Connectivity),
        BuiltinAction::OpenSettings
    ));
    assert!(matches!(
        player.input(Shortcut::Touch(Zone::Right)),
        BuiltinAction::OpenSettings
    ));
    assert!(matches!(
        player.input(Shortcut::Touch(Zone::Left)),
        BuiltinAction::Close
    ));
    assert!(matches!(
        BuiltinApp::back(&mut player),
        BuiltinAction::Close
    ));
    assert!(matches!(
        player.close(),
        Some(BuiltinCommand::Trmnl(PlayerCommand::Close))
    ));
}

#[test]
fn playback_select_opens_the_required_destination() {
    let mut player = Trmnl::default();
    player.update(PlayerUpdate::Preferences {
        source: Source::Cloud,
        seconds: 300,
        fullscreen: false,
    });
    player.update(PlayerUpdate::State(Status::Setup));
    assert!(matches!(
        player.input(Shortcut::Select),
        BuiltinAction::ConnectWifi
    ));

    player.set_wifi_online(true);
    assert!(matches!(
        player.input(Shortcut::Touch(Zone::Center)),
        BuiltinAction::OpenSettings
    ));
    assert!(matches!(
        BuiltinApp::view(&player, "Apps"),
        BuiltinView::App(view) if view.controls == ["Apps", "Configure", "Settings"]
    ));

    player.update(PlayerUpdate::Preferences {
        source: Source::Local,
        seconds: 300,
        fullscreen: false,
    });
    player.set_wifi_online(false);
    assert!(matches!(
        player.input(Shortcut::Select),
        BuiltinAction::Command(BuiltinCommand::Trmnl(PlayerCommand::Next))
    ));
}
