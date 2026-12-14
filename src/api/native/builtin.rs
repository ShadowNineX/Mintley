//! The shell routes input and the host handles commands from built-in apps.
use core::any::Any;

use super::{
    apps::AppId,
    clock, focus,
    navigation::NavigationInput,
    settings,
    touch::Gesture,
    trmnl::PlayerCommand,
    views::{AppView, SettingsView},
};

pub enum BuiltinCommand {
    Host(u32),
    Trmnl(PlayerCommand),
    Settings(settings::Navigation),
}

pub enum BuiltinAction {
    None,
    Changed,
    Command(BuiltinCommand),
    OpenSettings,
    ConnectWifi,
    DeviceTouch(Gesture),
    Close,
}

pub enum BuiltinReport<'a> {
    Text(&'a str),
    Focus(focus::View),
    Settings(settings::Update),
}

pub enum BuiltinView<'a> {
    App(AppView<'a>),
    Clock(clock::View),
    Focus(focus::View),
    Settings(SettingsView),
}

pub trait BuiltinApp: Any {
    fn id(&self) -> AppId;
    fn title(&self) -> &str;
    fn open(&mut self) -> Option<BuiltinCommand> {
        None
    }
    /// Keep the current app or launcher underneath this app.
    fn is_overlay(&self) -> bool {
        false
    }
    fn input(&mut self, input: NavigationInput) -> BuiltinAction;
    /// Return from the current tool or close the app when it has no inner view.
    fn back(&mut self) -> BuiltinAction {
        BuiltinAction::Close
    }
    /// Use the shell's immediate navigation steps for left and right taps.
    fn navigation_uses_steps(&self) -> bool {
        false
    }
    /// Route keyboard and touch input to the current text editor.
    fn typing(&self) -> bool {
        false
    }
    /// Send the connectivity shortcut to the app before using system Settings.
    fn handles_connectivity(&self) -> bool {
        false
    }
    /// Clean the e-ink panel when entering this app's foreground.
    fn clean_on_enter(&self) -> bool {
        false
    }
    /// Handle a raw gesture before the shell translates it to navigation.
    fn gesture(&mut self, _gesture: Gesture) -> Option<BuiltinAction> {
        None
    }
    /// Returns whether the report changed the app's view.
    fn report(&mut self, report: BuiltinReport<'_>) -> bool;
    fn close(&mut self) -> Option<BuiltinCommand> {
        None
    }
    /// Render using the host's return label when it overrides the app's default.
    fn view(&self, back: &'static str) -> BuiltinView<'_>;
}
