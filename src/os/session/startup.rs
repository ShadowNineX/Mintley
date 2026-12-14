//! Startup preference picker and one-shot launch handling.
use super::{Effect, Layer, Origin, Scene, Session};
use crate::apps::views::{Control, SettingsView};
use crate::os::{apps::AppId, navigation::NavigationInput as Input, touch::Zone};
use mintley_api::native::settings::Update;

#[derive(Default)]
pub(super) struct StartupPicker {
    focus: usize,
    armed: bool,
}
fn row(action: usize, label: &str, detail: &str) -> Control {
    Control {
        action: action as i32,
        label: label.into(),
        detail: detail.into(),
        enabled: true,
        ..Control::default()
    }
}
impl Session {
    /// Reflect a preference only after the platform has loaded or saved it.
    pub fn startup(&mut self, destination: Option<AppId>) {
        self.startup = destination;
        let label =
            destination.map_or_else(|| "Home".into(), |app| self.launcher.startup_label(app));
        self.settings_report(Update::StartupLabel(label));
        if matches!(self.layer, Layer::SETTINGS | Layer::Startup)
            || (self.layer == Layer::Foreground && self.scene == Scene::Home)
        {
            self.dirty = true;
            self.startup_picker.armed = false;
        }
    }
    /// Invoke once after the platform has loaded preferences and the catalog.
    pub fn boot(&mut self) -> Effect {
        if self.boot_called {
            return Effect::None;
        }
        self.boot_called = true;
        let Some(app) = self.startup else {
            return Effect::None;
        };
        if !self.launcher.startup_apps().any(|entry| entry == app)
            || (app == AppId::Trmnl && !self.settings().available())
        {
            return Effect::None;
        }
        let effect = self.open_app(app, Origin::Home);
        if let Effect::Run(launch) = effect {
            self.boot_pending = Some(launch);
        }
        self.dirty = true;
        effect
    }
    /// The host calls this if a startup launch fails before reporting a page.
    pub fn boot_failed(&mut self) {
        self.return_from_guest(Scene::Home);
        self.launcher.startup_failed();
        self.layer = Layer::Foreground;
        self.presented = None;
        self.dirty = true;
    }
    pub(super) fn open_startup(&mut self) {
        let entries: Vec<_> = self.launcher.startup_apps().collect();
        self.startup_picker.focus = self
            .startup
            .and_then(|app| entries.iter().position(|&a| a == app))
            .map_or(1, |i| i + 2);
        self.startup_picker.armed = false;
        self.layer = Layer::Startup;
        self.dirty = true;
    }
    pub(super) fn startup_catalog_changed(&mut self) {
        if self.layer == Layer::Startup {
            self.startup_picker.focus = 1;
            self.startup_picker.armed = false;
            self.dirty = true;
        }
        if let Some(app) = self.startup {
            let label = self.launcher.startup_label(app);
            self.settings_report(Update::StartupLabel(label));
        }
    }
    pub(super) fn startup_view(&mut self) -> SettingsView {
        let destinations = std::iter::once(None)
            .chain(self.launcher.startup_apps().map(Some))
            .collect::<Vec<_>>();
        let start = self.startup_picker.focus.saturating_sub(1) / 6 * 6;
        let entries = destinations
            .iter()
            .enumerate()
            .skip(start)
            .take(6)
            .map(|(i, app)| {
                let label = app.map_or_else(|| "Home".into(), |a| self.launcher.startup_label(a));
                row(
                    i + 1,
                    &label,
                    if *app == self.startup { "Current" } else { "" },
                )
            })
            .collect();
        self.startup_picker.armed = true;
        SettingsView {
            title: "Start on".into(),
            label: "At startup".into(),
            status: "Choose what opens when Mintley starts.".into(),
            focus: self.startup_picker.focus as i32,
            compact: true,
            controls: vec![row(0, "Back", "")],
            entries,
            ..SettingsView::default()
        }
    }
    pub(super) fn startup_input(&mut self, input: Input) -> Effect {
        let destinations = std::iter::once(None)
            .chain(self.launcher.startup_apps().map(Some))
            .collect::<Vec<_>>();
        let direction = match input {
            Input::Touch(Zone::Left) => -1,
            Input::Touch(Zone::Right) => 1,
            Input::Move(d) | Input::Vertical(d) | Input::Group(d) | Input::Page(d) => d.signum(),
            _ => 0,
        };
        if direction != 0 {
            self.startup_picker.focus = (self.startup_picker.focus as i32 + direction)
                .rem_euclid((destinations.len() + 1) as i32)
                as usize;
            self.startup_picker.armed = false;
            self.dirty = true;
            return Effect::None;
        }
        if input == Input::Back
            || input == Input::Connectivity
            || (input.activates() && self.startup_picker.armed && self.startup_picker.focus == 0)
        {
            self.layer = Layer::SETTINGS;
            self.dirty = true;
            return Effect::None;
        }
        if !input.activates() || !self.startup_picker.armed {
            return Effect::None;
        }
        let Some(&app) = destinations.get(self.startup_picker.focus.saturating_sub(1)) else {
            return Effect::None;
        };
        self.layer = Layer::SETTINGS;
        self.dirty = true;
        Effect::SetStartup(app)
    }
}
