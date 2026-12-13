use crate::apps::settings::Navigation as SettingsNav;
use crate::apps::trmnl::presentation::Navigation as PlayerNav;
use crate::os::{
    apps::{AppId, UserAppId},
    navigation::NavigationInput as Input,
    runtime::Event,
    touch::{Chord, ChordGesture, Gesture, Zone},
};

use super::{Layer, Origin, Scene, Session, launcher::Action};

/// The only work an input may ask the platform to do.
#[derive(Debug, Eq, PartialEq)]
#[must_use]
pub enum Effect {
    None,
    Exit,
    Device(Event),
    Radio(crate::apps::settings::Command),
    Trmnl(String),
    Run(UserAppId),
    Close,
    Remove(UserAppId),
    EnterFlashMode,
    HideNavigation(bool),
}

impl Session {
    pub fn gesture(&mut self, gesture: Gesture) -> Effect {
        if self.asleep {
            return Effect::Device(Event::Touch(gesture));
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
        if self.layer == Layer::Foreground {
            match self.scene {
                // A gesture on the device must never exit the simulator.
                Scene::Home if gesture == Gesture::Hold(Zone::Center) => return Effect::None,
                Scene::Timer(origin) => {
                    if gesture == Gesture::DoubleTap(Zone::Right) {
                        self.scene = origin.scene();
                        return Effect::None;
                    }
                    return Effect::Device(Event::Touch(gesture));
                }
                Scene::Apps if gesture == Gesture::Hold(Zone::Right) => {
                    return self.apps_input(Input::Delete);
                }
                _ => {}
            }
        }
        touch_navigation(gesture).map_or(Effect::None, |input| self.input(input))
    }

    pub fn input(&mut self, input: Input) -> Effect {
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
        match self.layer {
            Layer::Settings => return self.settings_input(input),
            Layer::Storage => {
                if input.goes_back() || input == Input::Connectivity {
                    self.layer = Layer::Settings;
                } else if input.activates() {
                    self.requested_resources = false;
                }
                return Effect::None;
            }
            Layer::ConfirmFlash => {
                if input.goes_back() {
                    self.layer = Layer::Settings;
                } else if input.activates() && self.presented == Some((self.scene, self.layer)) {
                    self.layer = Layer::Settings;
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
        if input == Input::Connectivity
            && !matches!(self.scene, Scene::Remove(_) | Scene::Player(_))
        {
            return self.open_settings();
        }
        match self.scene {
            Scene::Home => self.home_input(input),
            Scene::Apps => self.apps_input(input),
            Scene::Timer(origin) => match input {
                Input::Back => {
                    self.scene = origin.scene();
                    Effect::None
                }
                Input::Touch(zone) => Effect::Device(Event::Touch(Gesture::Tap(zone))),
                _ => Effect::None,
            },
            Scene::Player(origin) => self.player_input(input, origin),
            Scene::Guest(_) if input.goes_back() => {
                self.scene = Scene::Apps;
                self.guest = None;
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
        let before = self.launcher.home_focus();
        match input {
            Input::Back => return Effect::Exit,
            Input::Touch(Zone::Left) => self.launcher.move_home_focus(-1),
            Input::Touch(Zone::Right) => self.launcher.move_home_focus(1),
            Input::Page(delta) => self.launcher.home_edge(delta),
            Input::Move(delta) | Input::Group(delta) | Input::Vertical(delta) => {
                self.launcher.move_home_focus(delta)
            }
            _ if input.activates() => match self.launcher.home_action() {
                Action::Apps => self.scene = Scene::Apps,
                Action::Open(app) => return self.open_app(app, Origin::Home),
            },
            _ => {}
        }
        self.dirty |= self.launcher.home_focus() != before;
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
                if let AppId::User(id) = self.launcher.focused_app() {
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

    fn open_app(&mut self, app: AppId, origin: Origin) -> Effect {
        if self.needs_firmware() {
            return Effect::None;
        }
        match app {
            AppId::FocusTimer => {
                self.scene = Scene::Timer(origin);
                Effect::None
            }
            AppId::Settings => self.open_settings(),
            AppId::Trmnl => {
                self.scene = Scene::Player(origin);
                Effect::Trmnl(self.trmnl.open().into())
            }
            AppId::User(id) => {
                self.launcher.set_busy("Running app…");
                self.scene = Scene::Guest(id);
                Effect::Run(id)
            }
        }
    }

    fn open_settings(&mut self) -> Effect {
        self.layer = Layer::Settings;
        self.settings.open();
        Effect::None
    }

    /// Wi-Fi is a system destination. Leave the caller's page and selection
    /// intact, and let the user decide when to return, even after connecting.
    fn open_wifi(&mut self) -> Effect {
        self.wifi_caller = Some(self.layer);
        self.layer = Layer::Settings;
        self.settings.open_wifi();
        Effect::None
    }

    fn settings_input(&mut self, input: Input) -> Effect {
        self.dirty = true;
        match self.settings.input(input) {
            SettingsNav::Back => self.layer = Layer::Foreground,
            SettingsNav::ConfirmFlash => self.layer = Layer::ConfirmFlash,
            SettingsNav::HideNavigation(hidden) => return Effect::HideNavigation(hidden),
            SettingsNav::Storage => {
                self.layer = Layer::Storage;
                self.requested_resources = false;
            }
            SettingsNav::Open(AppId::Trmnl) => {
                self.layer = Layer::TrmnlSettings;
                return Effect::Trmnl(self.trmnl.open_settings(false));
            }
            SettingsNav::Command(command) => return Effect::Radio(command),
            SettingsNav::Open(_) | SettingsNav::None => {}
        }
        if self.settings.at_root()
            && let Some(caller) = self.wifi_caller.take()
        {
            self.layer = caller;
            if caller == Layer::TrmnlSettings && self.status.wifi_online() {
                return Effect::Trmnl(crate::apps::trmnl::wire::READ_SETTINGS.into());
            }
        }
        Effect::None
    }

    fn player_input(&mut self, input: Input, origin: Origin) -> Effect {
        match self.trmnl.player_input(input) {
            PlayerNav::ConnectWifi => self.open_wifi(),
            PlayerNav::Back => {
                self.scene = origin.scene();
                Effect::Trmnl(self.trmnl.close().into())
            }
            PlayerNav::Settings => {
                self.layer = Layer::TrmnlSettings;
                Effect::Trmnl(format!(
                    "{}{}",
                    self.trmnl.close(),
                    self.trmnl.open_settings(true)
                ))
            }
            PlayerNav::Command(command) => Effect::Trmnl(command),
            PlayerNav::Special(_) | PlayerNav::None => Effect::None,
        }
    }

    fn preferences_input(&mut self, input: Input) -> Effect {
        self.dirty = true;
        match self.trmnl.settings_input(input) {
            PlayerNav::ConnectWifi => self.open_wifi(),
            PlayerNav::Back if matches!(self.scene, Scene::Player(_)) => {
                self.layer = Layer::Foreground;
                Effect::Trmnl(crate::apps::trmnl::wire::RESUME.into())
            }
            PlayerNav::Back => {
                self.layer = Layer::Settings;
                Effect::None
            }
            PlayerNav::Special(action) if matches!(self.scene, Scene::Player(_)) => {
                self.layer = Layer::Foreground;
                Effect::Trmnl(action.command())
            }
            PlayerNav::Command(command) => Effect::Trmnl(command),
            PlayerNav::Special(_) | PlayerNav::Settings | PlayerNav::None => Effect::None,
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
