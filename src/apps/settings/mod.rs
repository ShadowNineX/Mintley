mod password;
mod storage;
#[cfg(test)]
#[path = "../../../tests/apps/settings.rs"]
mod tests;
mod view;

pub use crate::os::radio::{Command, Phase, Radio, Report};
use crate::os::radio::{Item, Network};
use crate::os::{apps::AppId, navigation::NavigationInput as Input, touch::Zone};
use password::Password;
use view::control;

const PAGE_SIZE: usize = 6;
const BACK: i32 = 0;
const WIFI: i32 = 1;
const BLE: i32 = 2;
const SCAN: i32 = 3;
const DISCONNECT: i32 = 4;
const PREVIOUS: i32 = 5;
const NEXT: i32 = 6;
const SYSTEM: i32 = 7;
const POWER: i32 = 8;
const FORGET: i32 = 9;
const FIRST_RESULT: i32 = 10;
const STORAGE: i32 = 100;
const NAVIGATION: i32 = 101;
const APP_SETTINGS: i32 = 200;

pub struct Settings {
    wifi: Network,
    ble: Network,
    radio: Radio,
    in_menu: bool,
    available: bool,
    pub(crate) flash_mode: bool,
    pub(crate) navigation_hidden: bool,
    focus: i32,
    page: usize,
    password: Option<Password>,
    wifi_saved: bool,
    confirm_forget: bool,
    pub(crate) resources: Option<crate::os::resources::Resources>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            wifi: Network::default(),
            ble: Network::default(),
            radio: Radio::Wifi,
            in_menu: true,
            available: true,
            flash_mode: false,
            navigation_hidden: false,
            focus: WIFI,
            page: 0,
            password: None,
            wifi_saved: false,
            confirm_forget: false,
            resources: None,
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub enum Navigation {
    None,
    Back,
    ConfirmFlash,
    HideNavigation(bool),
    Storage,
    Open(AppId),
    Command(Command),
}

impl Settings {
    /// Navigation stays in the app until it needs a service or its parent.
    pub fn input(&mut self, input: Input) -> Navigation {
        if !input.activates() {
            self.confirm_forget = false;
        }
        if self.in_menu && !self.typing() {
            if matches!(input, Input::Back | Input::Connectivity)
                || (input.activates() && self.focus == BACK)
            {
                return Navigation::Back;
            }
            if self.flash_mode && self.focus == SYSTEM && input.activates() {
                return Navigation::ConfirmFlash;
            }
            if self.focus == STORAGE && input.activates() {
                return Navigation::Storage;
            }
            if self.focus == NAVIGATION && input.activates() {
                return Navigation::HideNavigation(!self.navigation_hidden);
            }
            if input.activates()
                && let Some(app) = self.selected_app_settings()
            {
                return Navigation::Open(app);
            }
        }
        let command = match input {
            Input::Back | Input::Connectivity => self.back(),
            Input::Touch(Zone::Left) => self.move_focus(-1),
            Input::Touch(Zone::Right) => self.move_focus(1),
            Input::Vertical(delta) if self.typing() => self.move_group(delta),
            Input::Move(delta) | Input::Vertical(delta) => self.move_focus(delta),
            Input::Group(delta) | Input::Page(delta) => self.move_group(delta),
            Input::Select | Input::Touch(Zone::Center) => self.select(),
            Input::Character(ch) => self.type_char(ch),
            Input::Delete => self.delete(),
            Input::Sleep => None,
        };
        command.map_or(Navigation::None, Navigation::Command)
    }

    fn network(&self, radio: Radio) -> &Network {
        match radio {
            Radio::Wifi => &self.wifi,
            Radio::Ble => &self.ble,
        }
    }

    fn network_mut(&mut self, radio: Radio) -> &mut Network {
        match radio {
            Radio::Wifi => &mut self.wifi,
            Radio::Ble => &mut self.ble,
        }
    }

    pub fn set_available(&mut self, available: bool) -> bool {
        if self.available == available {
            return false;
        }
        self.available = available;
        if available && self.in_menu {
            self.focus = WIFI;
        }
        self.fix_focus();
        true
    }

    pub fn typing(&self) -> bool {
        self.password.is_some()
    }

    pub(crate) fn at_root(&self) -> bool {
        self.in_menu && !self.typing()
    }

    pub fn available(&self) -> bool {
        self.available
    }

    pub fn open(&mut self) {
        self.confirm_forget = false;
        self.in_menu = true;
        self.focus = WIFI;
        self.fix_focus();
    }

    pub(crate) fn open_wifi(&mut self) {
        self.open();
        self.activate(WIFI);
    }

    fn back(&mut self) -> Option<Command> {
        if self.typing() {
            return Some(Command::CloseKeyboard);
        }
        if !self.in_menu {
            self.in_menu = true;
            self.focus = if self.radio == Radio::Wifi { WIFI } else { BLE };
            self.fix_focus();
        }
        None
    }

    pub fn radio_summaries(&self) -> (String, String) {
        let summary = |network: &Network| {
            if !self.available {
                return "Unavailable".into();
            }
            if network.off {
                return "Off".into();
            }
            if network.phase == Phase::Connected
                && let Some(name) = &network.selected_name
            {
                return name.clone();
            }
            network.phase.label().into()
        };
        (summary(&self.wifi), summary(&self.ble))
    }

    pub fn update(&mut self, report: Report) -> bool {
        let radio = match report {
            Report::WifiSaved(saved) => {
                self.wifi_saved = saved;
                self.confirm_forget = false;
                if self.radio == Radio::Wifi && !self.in_menu && !self.typing() {
                    self.fix_focus();
                    return true;
                }
                return false;
            }
            Report::Power(radio, enabled, notice) => {
                let network = self.network_mut(radio);
                let changed = network.off == enabled;
                if changed {
                    *network = Network {
                        off: !enabled,
                        ..Network::default()
                    };
                }
                network.power_notice = notice;
                if radio == Radio::Wifi && !enabled {
                    self.password = None;
                }
                if changed && !self.in_menu && self.radio == radio {
                    self.page = 0;
                    self.focus = if enabled { SCAN } else { POWER };
                }
                return self.in_menu || self.radio == radio;
            }
            // A late driver callback cannot re-enable a disabled radio.
            Report::Reset(radio) | Report::Entry(radio, _) | Report::Status(radio, _, _)
                if self.network(radio).off =>
            {
                return false;
            }
            Report::Keyboard(state) => {
                if let Some(password) = &mut self.password {
                    if password.state.is_some_and(|old| {
                        old.locale != state.locale
                            || old.len != state.len
                            || old.invalid != state.invalid
                    }) {
                        password.layout_error = false;
                    }
                    password.state = Some(state);
                    return true;
                }
                return false;
            }
            Report::KeyboardClosed => return self.password.take().is_some(),
            Report::KeyboardLayoutError => {
                if let Some(password) = &mut self.password {
                    password.layout_error = true;
                    return true;
                }
                return false;
            }
            Report::KeyboardSubmitted => {
                if let Some(password) = self.password.take() {
                    self.set_connecting(&password.id);
                    return true;
                }
                return false;
            }
            Report::Reset(radio) => {
                self.network_mut(radio).entries.clear();
                if self.radio == radio {
                    self.page = 0;
                }
                radio
            }
            Report::Entry(radio, item) => {
                if !self.network_mut(radio).update_entry(radio, item) {
                    return false;
                }
                radio
            }
            Report::Status(radio, state, detail) => {
                let network = self.network_mut(radio);
                let was_scanning = network.phase == Phase::Scanning;
                network.power_notice.clear();
                network.phase = state;
                network.detail = detail;
                if matches!(network.phase, Phase::Idle | Phase::Error) {
                    network.selected_name = None;
                }
                if self.radio == radio {
                    if was_scanning && !self.in_menu && state == Phase::Ready {
                        self.focus = self
                            .actions()
                            .into_iter()
                            .find(|&action| action >= FIRST_RESULT)
                            .unwrap_or(SCAN);
                    }
                    self.fix_focus();
                }
                return (self.in_menu || self.radio == radio) && !self.typing();
            }
        };
        if self.radio == radio {
            self.fix_focus();
        }
        !self.in_menu && self.radio == radio && !self.typing()
    }

    fn move_focus(&mut self, direction: i32) -> Option<Command> {
        if self.typing() {
            return Some(Command::MoveKey(direction));
        }
        let actions = self.actions();
        let index = actions
            .iter()
            .position(|&action| action == self.focus)
            .unwrap_or_default();
        self.focus = actions[(index as i32 + direction).rem_euclid(actions.len() as i32) as usize];
        None
    }

    fn move_group(&mut self, direction: i32) -> Option<Command> {
        if self.typing() {
            return Some(Command::MoveRow(direction));
        }
        if self.in_menu {
            return self.move_focus(direction);
        }
        let last = self.network(self.radio).entries.len().saturating_sub(1) / PAGE_SIZE;
        self.page = (self.page as i32 + direction).clamp(0, last as i32) as usize;
        self.fix_focus();
        None
    }

    fn type_char(&self, character: char) -> Option<Command> {
        (self.typing() && !character.is_control()).then_some(Command::TypeKey(character))
    }

    fn delete(&self) -> Option<Command> {
        self.typing().then_some(Command::DeleteKey)
    }

    fn select(&mut self) -> Option<Command> {
        if self.typing() {
            Some(Command::SelectKey)
        } else {
            self.activate(self.focus)
        }
    }

    fn selected_app_settings(&self) -> Option<AppId> {
        let index = usize::try_from(self.focus.checked_sub(APP_SETTINGS)?).ok()?;
        self.in_menu
            .then(|| AppId::SYSTEM.get(index).copied())
            .flatten()
            .filter(|app| app.settings_title().is_some())
    }

    fn activate(&mut self, action: i32) -> Option<Command> {
        if self.typing() {
            return Some(Command::ActivateKey(action));
        }
        if !self.actions().contains(&action) {
            return None;
        }
        if action >= APP_SETTINGS {
            return None;
        }
        self.focus = action;
        let command = match action {
            BACK => self.back(),
            SYSTEM | STORAGE => None,
            WIFI | BLE => {
                self.radio = if action == WIFI {
                    Radio::Wifi
                } else {
                    Radio::Ble
                };
                self.in_menu = false;
                self.page = 0;
                self.focus = if self.network(self.radio).off {
                    POWER
                } else if self.network(self.radio).scan_allowed() {
                    SCAN
                } else {
                    DISCONNECT
                };
                None
            }
            POWER => Some(Command::Power(self.radio, self.network(self.radio).off)),
            SCAN => {
                let network = self.network_mut(self.radio);
                network.phase = Phase::Scanning;
                network.detail.clear();
                Some(Command::Scan(self.radio))
            }
            DISCONNECT => Some(Command::Disconnect(self.radio)),
            FORGET => {
                self.confirm_forget = !self.confirm_forget;
                (!self.confirm_forget).then_some(Command::ForgetWifi)
            }
            PREVIOUS => self.move_group(-1),
            NEXT => self.move_group(1),
            result => {
                let index = self.page * PAGE_SIZE + (result - FIRST_RESULT) as usize;
                let item = &self.network(self.radio).entries[index];
                let id = item.id.clone();
                if item.protected {
                    self.password = Some(Password::new(id.clone(), item.name.clone()));
                    Some(Command::OpenKeyboard(id))
                } else {
                    self.set_connecting(&id);
                    Some(Command::Connect(self.radio, id))
                }
            }
        };
        self.fix_focus();
        command
    }

    fn set_connecting(&mut self, id: &str) {
        let network = self.network_mut(self.radio);
        network.selected_name = network
            .entries
            .iter()
            .find(|entry| entry.id == id && !entry.name.is_empty())
            .map(|entry| entry.name.clone());
        network.phase = Phase::Connecting;
        network.detail.clear();
        self.focus = DISCONNECT;
    }

    fn page_entries(&self) -> impl Iterator<Item = &Item> {
        self.network(self.radio)
            .entries
            .iter()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
    }

    fn actions(&self) -> Vec<i32> {
        if self.in_menu {
            return self
                .menu_controls()
                .into_iter()
                .filter(|item| item.enabled)
                .map(|item| item.action)
                .collect();
        }
        if !self.available {
            return vec![BACK];
        }
        let network = self.network(self.radio);
        let mut actions = vec![BACK, POWER];
        if network.scan_allowed() {
            actions.push(SCAN);
        }
        if network.disconnect_allowed() {
            actions.push(DISCONNECT);
        }
        if self.radio == Radio::Wifi && self.wifi_saved {
            actions.push(FORGET);
        }
        if self.page > 0 {
            actions.push(PREVIOUS);
        }
        if network.entries.len() > (self.page + 1) * PAGE_SIZE {
            actions.push(NEXT);
        }
        if network.scan_allowed() {
            actions.extend(
                self.page_entries()
                    .enumerate()
                    .filter(|(_, item)| item.connectable)
                    .map(|(index, _)| FIRST_RESULT + index as i32),
            );
        }
        actions
    }

    fn fix_focus(&mut self) {
        if !self.available {
            self.focus = BACK;
            return;
        }
        if !self.actions().contains(&self.focus) {
            self.focus = if self.in_menu {
                WIFI
            } else if self.network(self.radio).off {
                POWER
            } else if self.network(self.radio).scan_allowed() {
                SCAN
            } else if self.network(self.radio).disconnect_allowed() {
                DISCONNECT
            } else {
                BACK
            };
        }
    }
}
