mod app;
mod password;
mod storage;
#[cfg(test)]
#[path = "../../../tests/apps/settings.rs"]
mod tests;
mod view;

pub use mintley_api::native::radio::{Command, Phase, Radio, Report};
use mintley_api::native::radio::{Item, Network};
pub use mintley_api::native::settings::Navigation;
use mintley_api::native::{apps::AppId, navigation::NavigationInput as Input, ssh, touch::Zone};
use password::Password;
use view::control;

const PAGE_SIZE: usize = 6;
const BACK: i32 = 0;
const WIFI: i32 = 1;
const BLE: i32 = 2;
const SCAN: i32 = 3;
const DISCONNECT: i32 = 4;
const PAIR: i32 = 5;
const FORGET_PAIRINGS: i32 = 6;
const SYSTEM: i32 = 7;
const POWER: i32 = 8;
const FORGET: i32 = 9;
const FIRST_RESULT: i32 = 10;
const STORAGE: i32 = 100;
const NAVIGATION: i32 = 101;
const APPS: i32 = 102;
const STARTUP: i32 = 103;
const HOME_SCREEN: i32 = 104;
const SSH: i32 = 105;
const SSH_RESET: i32 = 106;
const TIME_FORMAT: i32 = 107;
const HOSTNAME: i32 = 108;
const APP_SETTINGS: i32 = 200;

pub struct Settings {
    wifi: Network,
    ble: Network,
    radio: Radio,
    in_menu: bool,
    available: bool,
    pub flash_mode: bool,
    pub navigation_hidden: bool,
    pub twelve_hour: bool,
    pub hostname: String,
    pub startup_label: String,
    pub ssh_state: ssh::State,
    focus: i32,
    page: usize,
    password: Option<Password>,
    wifi_saved: bool,
    confirm_forget: bool,
    pub resources: Option<mintley_api::native::resources::Resources>,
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
            twelve_hour: false,
            hostname: "Mintley".into(),
            startup_label: "Home".into(),
            ssh_state: ssh::State::Off,
            focus: WIFI,
            page: 0,
            password: None,
            wifi_saved: false,
            confirm_forget: false,
            resources: None,
        }
    }
}

impl Settings {
    /// Most recent connectable BLE scan entries; this never starts a scan.
    pub fn connectable_ble_peers(&self) -> impl Iterator<Item = &Item> {
        self.ble
            .entries
            .iter()
            .filter(|item| self.ble.phase != Phase::Scanning && item.connectable)
    }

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
            if self.focus == SSH_RESET
                && input.activates()
                && self.available
                && matches!(self.ssh_state, ssh::State::Off | ssh::State::NeedsKey)
            {
                return Navigation::SshReset;
            }
            if self.focus == SSH && input.activates() && self.available {
                return match self.ssh_state {
                    ssh::State::Off | ssh::State::Failed => Navigation::Ssh(true),
                    ssh::State::NeedsKey => Navigation::SshSetup,
                    ssh::State::Starting | ssh::State::On => Navigation::Ssh(false),
                    ssh::State::Stopping => Navigation::None,
                };
            }
            if self.focus == HOME_SCREEN && input.activates() {
                return Navigation::HomeScreen;
            }
            if self.focus == STARTUP && input.activates() {
                return Navigation::Startup;
            }
            if self.focus == APPS && input.activates() {
                return Navigation::AppsPermissions;
            }
            if self.focus == STORAGE && input.activates() {
                return Navigation::Storage;
            }
            if self.focus == NAVIGATION && input.activates() {
                return Navigation::HideNavigation(!self.navigation_hidden);
            }
            if self.focus == TIME_FORMAT && input.activates() {
                return Navigation::SetTwelveHour(!self.twelve_hour);
            }
            if self.focus == HOSTNAME && input.activates() {
                return Navigation::Hostname;
            }
            if input.activates()
                && let Some(app) = self.selected_app_settings()
            {
                return Navigation::Open(app);
            }
        }
        if !self.in_menu
            && !self.typing()
            && input.activates()
            && self.radio_actions().any(|action| action == self.focus)
        {
            match self.focus {
                PAIR => return Navigation::PairDevice,
                FORGET_PAIRINGS => return Navigation::ForgetPairings,
                _ => {}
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

    pub fn at_root(&self) -> bool {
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

    pub fn open_wifi(&mut self) {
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

    pub fn wifi_address(&self) -> Option<std::net::Ipv4Addr> {
        if self.available && !self.wifi.off && self.wifi.phase == Phase::Connected {
            self.wifi.station_ip
        } else {
            None
        }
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
            Report::Pairing(..) | Report::PairingEnded(_) => return false,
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
                // Both drivers send this immediately before Scanning.
                return false;
            }
            Report::Entry(radio, item) => {
                let network = self.network_mut(radio);
                if !network.update_entry(radio, item) || network.phase == Phase::Scanning {
                    return false;
                }
                radio
            }
            Report::Status(radio, state, detail) => {
                let network = self.network_mut(radio);
                let was_scanning = network.phase == Phase::Scanning;
                let repeated_scan = was_scanning
                    && state == Phase::Scanning
                    && network.detail == detail
                    && network.power_notice.is_empty();
                if was_scanning && matches!(state, Phase::Idle | Phase::Error) {
                    network.entries.clear();
                }
                network.set_status(radio, state, detail);
                if repeated_scan {
                    return false;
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
        let controls = if self.in_menu {
            self.actions()
        } else {
            self.radio_actions().collect()
        };
        let entries = if self.in_menu {
            0
        } else {
            self.browsable_result_count()
        };
        // Move through all results in scan order, including across page edges.
        // The fixed controls appear on every page but take one place in the cycle.
        let index = self.result_index(entries).map_or_else(
            || {
                controls
                    .iter()
                    .position(|&action| action == self.focus)
                    .unwrap_or_default()
            },
            |result| controls.len() + result,
        );
        let total = controls.len() + entries;
        let next = (index as i64 + i64::from(direction)).rem_euclid(total as i64) as usize;
        if let Some(&action) = controls.get(next) {
            self.focus = action;
        } else {
            self.focus_result(next - controls.len());
        }
        None
    }

    fn move_group(&mut self, direction: i32) -> Option<Command> {
        if self.typing() {
            return Some(Command::MoveRow(direction));
        }
        if self.in_menu {
            return self.move_focus(direction);
        }
        let visible = self.visible_results().len();
        let last = visible.saturating_sub(1) / PAGE_SIZE;
        let page = self
            .page
            .saturating_add_signed(direction as isize)
            .min(last);
        if page != self.page {
            let entries = self.browsable_result_count();
            if entries > 0 {
                let offset = self
                    .result_index(entries)
                    .map_or(0, |result| result % PAGE_SIZE);
                self.focus_result((page * PAGE_SIZE + offset).min(entries - 1));
            } else {
                self.page = page;
                self.fix_focus();
            }
        }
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
                self.page = 0;
                Some(Command::Scan(self.radio))
            }
            PAIR | FORGET_PAIRINGS => None,
            DISCONNECT => Some(Command::Disconnect(self.radio)),
            FORGET => {
                self.confirm_forget = !self.confirm_forget;
                (!self.confirm_forget).then_some(Command::ForgetWifi)
            }
            result => {
                let index = self.page * PAGE_SIZE + (result - FIRST_RESULT) as usize;
                let network = self.network(self.radio);
                let item = &network.entries[index];
                if !network.scan_allowed() || !item.connectable {
                    return None;
                }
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

    fn visible_results(&self) -> &[Item] {
        let network = self.network(self.radio);
        if network.off || network.phase == Phase::Scanning {
            &[]
        } else {
            &network.entries
        }
    }

    fn browsable_result_count(&self) -> usize {
        let network = self.network(self.radio);
        if self.available
            && (network.scan_allowed()
                || (self.radio == Radio::Ble && network.phase == Phase::Connected))
        {
            self.visible_results().len()
        } else {
            0
        }
    }

    fn result_index(&self, count: usize) -> Option<usize> {
        let slot = usize::try_from(self.focus.checked_sub(FIRST_RESULT)?).ok()?;
        (slot < PAGE_SIZE)
            .then_some(slot + self.page * PAGE_SIZE)
            .filter(|&index| index < count)
    }

    fn focus_result(&mut self, index: usize) {
        self.page = index / PAGE_SIZE;
        self.focus = FIRST_RESULT + (index % PAGE_SIZE) as i32;
    }

    fn page_entries(&self) -> impl Iterator<Item = &Item> {
        self.visible_results()
            .iter()
            .skip(self.page * PAGE_SIZE)
            .take(PAGE_SIZE)
    }

    fn radio_actions(&self) -> impl Iterator<Item = i32> + use<> {
        let network = self.network(self.radio);
        let pair_actions = self.available
            && self.radio == Radio::Ble
            && !network.off
            && matches!(network.phase, Phase::Idle | Phase::Ready | Phase::Error);
        [
            (BACK, true),
            (POWER, self.available),
            (SCAN, self.available && network.scan_allowed()),
            (PAIR, pair_actions),
            (FORGET_PAIRINGS, pair_actions),
            (DISCONNECT, self.available && network.disconnect_allowed()),
            (
                FORGET,
                self.available && self.radio == Radio::Wifi && self.wifi_saved,
            ),
        ]
        .into_iter()
        .filter_map(|(action, available)| available.then_some(action))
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
        let count = self
            .browsable_result_count()
            .saturating_sub(self.page * PAGE_SIZE)
            .min(PAGE_SIZE);
        self.radio_actions()
            .chain((0..count).map(|index| FIRST_RESULT + index as i32))
            .collect()
    }

    fn fix_focus(&mut self) {
        if !self.available && !self.in_menu {
            self.focus = BACK;
            return;
        }
        if !self.actions().contains(&self.focus) {
            self.focus = if self.in_menu {
                self.actions().first().copied().unwrap_or(BACK)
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
