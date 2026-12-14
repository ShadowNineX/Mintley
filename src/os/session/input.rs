use crate::apps::trmnl::{PlayerCommand, presentation::Navigation as PlayerNav};
use crate::os::{
    apps::{AppId, GuestLaunch, GuestReport, UserAppId},
    navigation::NavigationInput as Input,
    runtime::Event,
    touch::{Chord, ChordGesture, Gesture, Zone},
};
use mintley_api::native::settings::Navigation as SettingsNav;

use super::{BuiltinAction, BuiltinCommand, Layer, Origin, Scene, Session};

/// The only work an input may ask the platform to do.
#[derive(Debug, Eq, PartialEq)]
#[must_use]
pub enum Effect {
    None,
    Exit,
    Device(Event),
    Radio(crate::apps::settings::Command),
    Trmnl(PlayerCommand),
    Run(GuestLaunch),
    BuiltinCommand(AppId, u32),
    Answer(u64, crate::os::permissions::Choice),
    InspectAccess(AppId),
    StopService(u64),
    SetStartup(Option<AppId>),
    SetHome(crate::os::home::Layout),
    SetSsh(bool),
    SetupSsh,
    ChangeAccess(
        u64,
        crate::os::permissions::Permission,
        Option<crate::os::permissions::Choice>,
    ),
    ChangeScopedAccess(
        u64,
        crate::os::permissions::Permission,
        crate::os::permissions::Scope,
        crate::os::permissions::Choice,
    ),
    Close,
    Remove(UserAppId),
    EnterFlashMode,
    HideNavigation(bool),
    SetTwelveHour(bool),
    SetHostname(mintley_api::native::hostname::Hostname),
}

impl Session {
    pub fn gesture(&mut self, gesture: Gesture) -> Effect {
        if self.asleep {
            return Effect::Device(Event::Touch(gesture));
        }
        if self.clock_alert_active() || self.permission.is_some() {
            return match gesture {
                Gesture::Tap(zone) => self.input(Input::Touch(zone)),
                _ => Effect::None,
            };
        }
        if matches!(self.layer, Layer::Pairing | Layer::ConfirmForgetPairings) {
            return match gesture {
                Gesture::Tap(zone) => self.input(Input::Touch(zone)),
                Gesture::Hold(Zone::Center) => self.input(Input::Back),
                _ => Effect::None,
            };
        }
        // A tap while exploring the strip must never type or submit a key.
        // A hold fires once. Cancel uses the same deliberate selection.
        if self.typing() {
            match gesture {
                Gesture::Hold(Zone::Left) => return self.input(Input::Delete),
                Gesture::Hold(Zone::Center) => return self.input(Input::Select),
                Gesture::Hold(Zone::Right) | Gesture::Chord(_, _) => return Effect::None,
                _ => {}
            }
        }
        if let Some(id) = self.active_builtin()
            && let Some(action) = self
                .builtins
                .get_mut(id)
                .and_then(|entry| entry.app.gesture(gesture))
        {
            return self.builtin_action(id, action);
        }
        if self.layer == Layer::Foreground {
            match self.scene {
                // A gesture on the device must never exit the simulator.
                Scene::Home if gesture == Gesture::Hold(Zone::Center) => {
                    self.scene = Scene::Apps;
                    self.dirty = true;
                    return Effect::None;
                }
                Scene::Home if gesture == Gesture::Hold(Zone::Left) => return self.open_settings(),
                Scene::Apps if gesture == Gesture::Hold(Zone::Right) => {
                    return self.apps_input(Input::Delete);
                }
                _ => {}
            }
        }
        touch_navigation(gesture).map_or(Effect::None, |input| self.input(input))
    }

    pub fn input(&mut self, input: Input) -> Effect {
        if self.clock_alert_active() {
            self.dirty |= self.builtins.clock.answer_alert(input);
            return Effect::None;
        }
        if self.permission.is_some() && !self.asleep {
            use crate::os::permissions::Choice;
            let pending = self.permission.as_ref().unwrap();
            if !pending.shown {
                return Effect::None;
            }
            let stale = pending.scene != self.scene || pending.layer != self.layer;
            let choice = if stale {
                Some(Choice::Back)
            } else {
                match input {
                    Input::Touch(Zone::Left) => Some(Choice::Deny),
                    Input::Touch(Zone::Center) | Input::Select => Some(Choice::WhileOpen),
                    Input::Touch(Zone::Right) => Some(Choice::Always),
                    Input::Back => Some(Choice::Back),
                    _ => None,
                }
            };
            if let Some(choice) = choice {
                let token = self.permission.take().unwrap().prompt.token;
                self.presented = None;
                self.dirty = true;
                return Effect::Answer(token, choice);
            }
            return Effect::None;
        }
        if self.typing() && input == Input::Touch(Zone::Center) {
            return Effect::None;
        }
        if self.asleep {
            return match input {
                Input::Touch(zone) => Effect::Device(Event::Touch(Gesture::Tap(zone))),
                Input::Sleep => Effect::Device(Event::ToggleSleep),
                Input::Back => Effect::Exit,
                _ => Effect::None,
            };
        }
        if input == Input::Sleep && self.layer != Layer::SshSetup {
            self.dismiss_bluetooth_prompt();
            return Effect::Device(Event::ToggleSleep);
        }
        match self.layer {
            Layer::Builtin(id) => return self.builtin_input(id, input),
            Layer::Access => return self.access_input(input),
            Layer::Startup => return self.startup_input(input),
            Layer::HomeEditor => return self.home_editor_input(input),
            Layer::Hostname => return self.hostname_input(input),
            Layer::Pairing => return self.pairing_input(input),
            Layer::ConfirmForgetPairings => return self.forget_pairings_input(input),
            Layer::ConfirmSshReset => {
                if input.goes_back() || input == Input::Connectivity {
                    self.layer = Layer::SETTINGS;
                    self.dirty = true;
                } else if input.activates()
                    && self.presented == Some((self.scene, self.layer))
                    && matches!(
                        self.settings().ssh_state,
                        crate::os::ssh::State::Off | crate::os::ssh::State::NeedsKey
                    )
                    && self.settings().available()
                {
                    self.ssh_code = None;
                    self.layer = Layer::SshSetup;
                    self.presented = None;
                    self.dirty = true;
                    return Effect::SetupSsh;
                }
                return Effect::None;
            }
            Layer::SshSetup => {
                if input == Input::Sleep {
                    self.dismiss_ssh_setup();
                    return Effect::None;
                }
                if input.goes_back() || input == Input::Connectivity {
                    self.dismiss_ssh_setup();
                }
                return Effect::None;
            }
            Layer::DeviceStatus => {
                if input.goes_back() {
                    self.layer = Layer::Foreground;
                } else if input.activates() {
                    self.requested_resources = false;
                } else if matches!(input, Input::Connectivity | Input::Touch(Zone::Right)) {
                    return self.open_settings();
                }
                return Effect::None;
            }
            Layer::Storage => {
                if input.goes_back() || input == Input::Connectivity {
                    self.layer = Layer::SETTINGS;
                } else if input.activates() {
                    self.requested_resources = false;
                }
                return Effect::None;
            }
            Layer::ConfirmFlash => {
                if input.goes_back() {
                    self.layer = Layer::SETTINGS;
                } else if input.activates() && self.presented == Some((self.scene, self.layer)) {
                    self.layer = Layer::SETTINGS;
                    return Effect::EnterFlashMode;
                }
                return Effect::None;
            }
            Layer::FlashMode => return Effect::None,
            Layer::TrmnlSettings => return self.preferences_input(input),
            Layer::Foreground => {}
        }
        if input == Input::Sleep {
            return Effect::Device(Event::ToggleSleep);
        }
        if input == Input::Connectivity && !matches!(self.scene, Scene::Remove(_)) {
            let app_handles_connectivity = matches!(
                self.scene,
                Scene::Builtin(id, _) if self.builtins.get(id)
                    .is_some_and(|entry| entry.app.handles_connectivity())
            );
            if !app_handles_connectivity {
                return self.open_settings();
            }
        }
        match self.scene {
            Scene::Home => self.home_input(input),
            Scene::Apps => self.apps_input(input),
            Scene::Builtin(id, _) => self.builtin_input(id, input),
            Scene::Guest(_) if input.goes_back() => {
                self.return_from_guest(Scene::Apps);
                Effect::Close
            }
            Scene::Remove(id)
                if input.activates()
                    && self.presented == Some((self.scene, self.layer))
                    && self.launcher.contains(id)
                    && self.launcher.can_open() =>
            {
                self.launcher.set_busy("Removing app…");
                self.scene = Scene::Apps;
                Effect::Remove(id)
            }
            Scene::Remove(_) if input.goes_back() => {
                self.scene = Scene::Apps;
                Effect::None
            }
            Scene::Remove(_) | Scene::Guest(_) => Effect::None,
        }
    }

    fn home_input(&mut self, input: Input) -> Effect {
        let count = self.home.len();
        match input {
            Input::Back => return Effect::Exit,
            Input::Touch(Zone::Left) | Input::Move(-1) => self.move_home(-1),
            Input::Touch(Zone::Right) | Input::Move(1) => self.move_home(1),
            Input::Move(d) | Input::Group(d) | Input::Vertical(d) | Input::Page(d) => {
                self.move_home(d.signum())
            }
            _ if input.activates() && count > 0 => return self.open_home_widget(),
            _ if input.activates() => self.open_home_editor(),
            _ => {}
        }
        Effect::None
    }
    fn apps_input(&mut self, input: Input) -> Effect {
        let before = self.launcher.app_focus();
        match input {
            Input::Back => self.scene = Scene::Home,
            Input::Touch(Zone::Left) => self.launcher.move_app_focus(-1),
            Input::Touch(Zone::Right) => self.launcher.move_app_focus(1),
            Input::Page(delta) => self.launcher.move_page(delta),
            Input::Move(delta) | Input::Group(delta) => self.launcher.move_app_focus(delta),
            Input::Vertical(delta) => self.launcher.move_row(delta),
            Input::Delete if self.launcher.can_open() => {
                if let AppId::User(id) = self.launcher.focused_app()
                    && !self.launcher.is_builtin(id)
                {
                    self.presented = None;
                    self.scene = Scene::Remove(id);
                }
            }
            _ if input.activates() && self.launcher.can_open() => {
                return self.open_app(self.launcher.focused_app(), Origin::Apps);
            }
            _ => {}
        }
        self.dirty |= self.launcher.app_focus() != before;
        Effect::None
    }

    pub(super) fn open_app(&mut self, app: AppId, origin: Origin) -> Effect {
        if app == AppId::Trmnl && !self.settings().available() {
            return Effect::None;
        }
        if let Some(entry) = self.builtins.get_mut(app) {
            if entry.app.is_overlay() {
                self.layer = Layer::Builtin(app);
            } else {
                self.scene = Scene::Builtin(app, origin);
            }
            self.dirty = true;
            return entry
                .app
                .open()
                .map_or(Effect::None, |command| self.builtin_effect(app, command));
        }
        match app {
            AppId::Clock | AppId::FocusTimer | AppId::Settings | AppId::Trmnl => Effect::None,
            AppId::User(id) => {
                let Some(sequence) = self.last_guest_launch.checked_add(1) else {
                    return Effect::None;
                };
                let launch = GuestLaunch::new(id, sequence).expect("a new launch has a sequence");
                self.last_guest_launch = sequence;
                self.guest = None;
                self.launcher.guest(GuestReport::Running);
                self.scene = Scene::Guest(launch);
                Effect::Run(launch)
            }
        }
    }

    fn builtin_input(&mut self, id: AppId, input: Input) -> Effect {
        let app = &mut self.builtins.get_mut(id).expect("registered app").app;
        let action = if input == Input::Back {
            app.back()
        } else {
            app.input(input)
        };
        self.builtin_action(id, action)
    }

    fn builtin_action(&mut self, id: AppId, action: BuiltinAction) -> Effect {
        match action {
            BuiltinAction::None | BuiltinAction::Changed => {
                self.dirty |= matches!(action, BuiltinAction::Changed);
                if id == AppId::Settings && self.wifi_caller.is_some() && self.settings().at_root()
                {
                    return self.close_builtin(id);
                }
                Effect::None
            }
            BuiltinAction::Command(command) => {
                self.dirty |= matches!(command, BuiltinCommand::Host(_));
                self.builtin_effect(id, command)
            }
            BuiltinAction::DeviceTouch(gesture) => Effect::Device(Event::Touch(gesture)),
            BuiltinAction::OpenSettings if id == AppId::Trmnl => self.open_trmnl_settings(true),
            BuiltinAction::ConnectWifi if id == AppId::Trmnl => self.open_wifi(),
            BuiltinAction::OpenSettings | BuiltinAction::ConnectWifi => Effect::None,
            BuiltinAction::Close => self.close_builtin(id),
        }
    }

    fn close_builtin(&mut self, id: AppId) -> Effect {
        if self.active_builtin() != Some(id) {
            return Effect::None;
        }
        let command = self
            .builtins
            .get_mut(id)
            .expect("registered app")
            .app
            .close();
        let mut fallback = Effect::None;
        if self.layer == Layer::Builtin(id) {
            self.layer = Layer::Foreground;
            if id == AppId::Settings
                && let Some(caller) = self.wifi_caller.take()
            {
                self.layer = caller;
                if caller == Layer::TrmnlSettings && self.status.wifi_online() {
                    fallback = Effect::Trmnl(PlayerCommand::ReadSettings);
                }
            }
        } else if let Scene::Builtin(_, origin) = self.scene {
            self.scene = origin.scene();
        }
        self.dirty = true;
        command.map_or(fallback, |command| self.builtin_effect(id, command))
    }

    fn builtin_effect(&mut self, id: AppId, command: BuiltinCommand) -> Effect {
        match command {
            BuiltinCommand::Host(command) => Effect::BuiltinCommand(id, command),
            BuiltinCommand::Trmnl(command) if id == AppId::Trmnl => Effect::Trmnl(command),
            BuiltinCommand::Settings(action)
                if id == AppId::Settings && self.active_builtin() == Some(id) =>
            {
                self.settings_action(action)
            }
            BuiltinCommand::Trmnl(_) | BuiltinCommand::Settings(_) => Effect::None,
        }
    }

    fn open_settings(&mut self) -> Effect {
        self.open_app(AppId::Settings, Origin::Home)
    }

    fn open_trmnl_settings(&mut self, from_player: bool) -> Effect {
        self.layer = Layer::TrmnlSettings;
        Effect::Trmnl(self.builtins.trmnl_mut().open_settings(from_player))
    }

    /// Wi-Fi is a system destination. Leave the caller's page and selection
    /// intact, and let the user decide when to return, even after connecting.
    fn open_wifi(&mut self) -> Effect {
        self.wifi_caller = Some(self.layer);
        self.layer = Layer::SETTINGS;
        self.builtins.settings_mut().open_wifi();
        Effect::None
    }

    fn settings_action(&mut self, action: SettingsNav) -> Effect {
        self.dirty = true;
        match action {
            SettingsNav::Back => return self.close_builtin(AppId::Settings),
            SettingsNav::ConfirmFlash => self.layer = Layer::ConfirmFlash,
            SettingsNav::SetTwelveHour(enabled) => return Effect::SetTwelveHour(enabled),
            SettingsNav::Hostname => self.open_hostname_editor(),
            SettingsNav::PairDevice => return self.open_pairing(),
            SettingsNav::ForgetPairings => {
                self.layer = Layer::ConfirmForgetPairings;
                self.presented = None;
            }
            SettingsNav::HideNavigation(hidden) => return Effect::HideNavigation(hidden),
            SettingsNav::Ssh(enabled) => return Effect::SetSsh(enabled),
            SettingsNav::SshReset => {
                self.layer = Layer::ConfirmSshReset;
                self.presented = None;
            }
            SettingsNav::SshSetup => {
                self.ssh_code = None;
                self.layer = Layer::SshSetup;
                return Effect::SetupSsh;
            }
            SettingsNav::HomeScreen => {
                self.open_home_editor();
            }
            SettingsNav::Startup => {
                self.open_startup();
            }
            SettingsNav::AppsPermissions => {
                self.access.reset();
                self.layer = Layer::Access;
            }
            SettingsNav::Storage => {
                self.layer = Layer::Storage;
                self.requested_resources = false;
            }
            SettingsNav::Open(AppId::Trmnl) => return self.open_trmnl_settings(false),
            SettingsNav::Command(command) => return Effect::Radio(command),
            SettingsNav::Open(_) | SettingsNav::None => {}
        }
        Effect::None
    }

    fn preferences_input(&mut self, input: Input) -> Effect {
        self.dirty = true;
        match self.builtins.trmnl_mut().settings_input(input) {
            PlayerNav::ConnectWifi => self.open_wifi(),
            PlayerNav::Back if self.trmnl_is_open() => {
                self.layer = Layer::Foreground;
                Effect::Trmnl(PlayerCommand::Resume)
            }
            PlayerNav::Back => {
                self.layer = Layer::SETTINGS;
                Effect::None
            }
            PlayerNav::Special(action) if self.trmnl_is_open() => {
                self.layer = Layer::Foreground;
                Effect::Trmnl(PlayerCommand::Special(action))
            }
            PlayerNav::Command(command) => Effect::Trmnl(command),
            PlayerNav::Special(_) | PlayerNav::None => Effect::None,
        }
    }
}

fn touch_navigation(gesture: Gesture) -> Option<Input> {
    match gesture {
        Gesture::Tap(zone) | Gesture::DoubleTap(zone) => Some(Input::Touch(zone)),
        Gesture::Hold(Zone::Center) => Some(Input::Back),
        Gesture::SwipeLeftThreeZones => Some(Input::Page(-1)),
        Gesture::SwipeRightThreeZones => Some(Input::Page(1)),
        Gesture::SwipeLeft
        | Gesture::FlickLeft
        | Gesture::SwipeLeftTwoZones
        | Gesture::Hold(Zone::Left) => Some(Input::Group(-1)),
        Gesture::SwipeRight
        | Gesture::FlickRight
        | Gesture::SwipeRightTwoZones
        | Gesture::Hold(Zone::Right) => Some(Input::Group(1)),
        Gesture::Chord(Chord::LeftCenter, ChordGesture::Tap) => Some(Input::Vertical(-1)),
        Gesture::Chord(Chord::CenterRight, ChordGesture::Tap) => Some(Input::Vertical(1)),
        Gesture::Chord(_, _) => None,
    }
}
