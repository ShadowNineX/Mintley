//! Requests and acknowledged host state for System Settings.

use alloc::string::String;

use super::{apps::AppId, hostname::Hostname, radio, resources::Resources, ssh};

#[derive(Debug, Eq, PartialEq)]
pub enum Navigation {
    None,
    Back,
    ConfirmFlash,
    HideNavigation(bool),
    SetTwelveHour(bool),
    Hostname,
    PairDevice,
    ForgetPairings,
    Storage,
    AppsPermissions,
    Startup,
    HomeScreen,
    Ssh(bool),
    SshSetup,
    SshReset,
    Open(AppId),
    Command(radio::Command),
}

pub enum Update {
    Radio(radio::Report),
    Available(bool),
    EnableFlashMode,
    NavigationHidden(bool),
    TwelveHour(bool),
    Hostname(Hostname),
    StartupLabel(String),
    Ssh(ssh::State),
    Resources(Resources),
}
