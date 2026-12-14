//! Home widget routing and editor; layouts are persisted by the host.
use super::{BuiltinView, Effect, Layer, Origin, Scene, Session};
use crate::apps::views::{Control, SettingsView};
use crate::os::{
    apps::AppId,
    home::{Kind, Layout, MAX_WIDGETS},
    navigation::NavigationInput as Input,
    touch::Zone,
};
use crate::ui::{AppCard, AppCardKind};
use mintley_api::native::focus::View;

#[derive(Clone, Copy, Default)]
enum EditorPage {
    #[default]
    List,
    Edit(usize),
    Add,
}
#[derive(Default)]
pub(super) struct HomeEditor {
    page: EditorPage,
    from_home: bool,
    focus: usize,
    armed: bool,
    saving: bool,
}
fn row(i: usize, label: &str, detail: &str) -> Control {
    Control {
        action: i as i32,
        label: label.into(),
        detail: detail.into(),
        enabled: true,
        ..Control::default()
    }
}
impl Session {
    pub fn home_layout(&mut self, layout: Layout) {
        let selected = self.home.get(self.home_focus).map(|w| w.kind);
        self.home = layout;
        self.home_focus = selected
            .and_then(|kind| layout.position(kind))
            .unwrap_or_else(|| self.home_focus.min(layout.len().saturating_sub(1)));
        if matches!(self.home_editor.page, EditorPage::Edit(index) if index >= layout.len()) {
            self.home_editor.page = EditorPage::List;
            self.home_editor.focus = 0;
        }
        self.home_editor.saving = false;
        self.home_editor.armed = false;
        self.dirty = true;
    }
    pub(super) fn home_catalog_changed(&mut self) {
        if self.layer == Layer::HomeEditor {
            self.home_editor.armed = false;
            self.dirty = true;
        }
    }
    fn home_name(&self, kind: Kind) -> String {
        match kind {
            Kind::Clock => "Clock".into(),
            Kind::Focus => "Focus timer".into(),
            Kind::Status => "Device status".into(),
            Kind::Trmnl => "TRMNL".into(),
            Kind::Apps => "Apps".into(),
            Kind::Settings => "Settings".into(),
            Kind::Shortcut(id) => self.launcher.startup_label(AppId::User(id)),
        }
    }
    fn widget_available(&self, kind: Kind) -> bool {
        match kind {
            Kind::Shortcut(id) => self.launcher.contains(id),
            Kind::Trmnl => self.settings().available(),
            _ => true,
        }
    }
    pub(super) fn home_can_open(&self) -> bool {
        self.home
            .get(self.home_focus)
            .is_some_and(|w| self.widget_available(w.kind))
    }

    fn focus_detail(&self) -> String {
        let Some(BuiltinView::Focus(view)) = self
            .builtins
            .get(AppId::FocusTimer)
            .map(|entry| entry.app.view("Home"))
        else {
            return "Unavailable".into();
        };
        match view {
            View::Ready => "Ready".into(),
            View::Running(minutes) => format!("{minutes} min left"),
            View::Paused(minutes) => format!("{minutes} min paused"),
            View::Finished => "Complete".into(),
        }
    }

    pub(super) fn home_entries(&self) -> Vec<AppCard> {
        let current_page = self.home.placement(self.home_focus).map_or(0, |p| p.0);
        self.home
            .iter()
            .enumerate()
            .filter_map(|(i, widget)| {
                let (page, row, column) = self.home.placement(i)?;
                if page != current_page {
                    return None;
                }
                let kind = match widget.kind {
                    Kind::Clock => AppCardKind::Clock,
                    Kind::Focus => AppCardKind::Timer,
                    Kind::Status => AppCardKind::Status,
                    Kind::Trmnl => AppCardKind::Trmnl,
                    Kind::Apps => AppCardKind::Apps,
                    Kind::Settings => AppCardKind::Settings,
                    Kind::Shortcut(_) => AppCardKind::Shortcut,
                };
                let detail = if widget.kind != Kind::Clock && !self.widget_available(widget.kind) {
                    "Unavailable".into()
                } else {
                    match widget.kind {
                        Kind::Clock => self
                            .status
                            .minute
                            .map_or_else(|| "--:--".into(), |m| self.time_format().format(m)),
                        Kind::Focus => self.focus_detail(),
                        Kind::Status => self.status.battery.map_or_else(
                            || "Battery unavailable".into(),
                            |b| format!("Battery {b}%"),
                        ),
                        Kind::Trmnl => "Your playlist".into(),
                        Kind::Apps => format!("{} apps", self.launcher.app_count()),
                        Kind::Settings => self.settings().radio_summaries().0,
                        Kind::Shortcut(_) => "Open app".into(),
                    }
                };
                Some(AppCard {
                    label: self.home_name(widget.kind).into(),
                    detail: detail.into(),
                    kind,
                    action: i as i32,
                    row: row as i32,
                    column: column as i32,
                    wide: widget.wide,
                })
            })
            .collect()
    }
    pub(super) fn move_home(&mut self, direction: i32) {
        if self.home.is_empty() || direction == 0 {
            return;
        }
        self.home_focus =
            (self.home_focus as i32 + direction).rem_euclid(self.home.len() as i32) as usize;
        self.dirty = true;
    }
    pub(super) fn open_home_widget(&mut self) -> Effect {
        let Some(widget) = self.home.get(self.home_focus) else {
            return Effect::None;
        };
        if !self.widget_available(widget.kind) {
            return Effect::None;
        }
        match widget.kind {
            Kind::Apps => {
                self.scene = Scene::Apps;
                self.dirty = true;
                Effect::None
            }
            Kind::Settings => self.open_app(AppId::Settings, Origin::Home),
            Kind::Status => {
                self.layer = Layer::DeviceStatus;
                self.requested_resources = false;
                self.dirty = true;
                Effect::None
            }
            Kind::Focus => self.open_app(AppId::FocusTimer, Origin::Home),
            Kind::Trmnl => self.open_app(AppId::Trmnl, Origin::Home),
            Kind::Clock => self.open_app(AppId::Clock, Origin::Home),
            Kind::Shortcut(id) => self.open_app(AppId::User(id), Origin::Home),
        }
    }
    pub(super) fn open_home_editor(&mut self) {
        self.home_editor = HomeEditor::default();
        if self.layer == Layer::Foreground && self.home.is_empty() {
            self.home_editor.from_home = true;
            self.home_editor.page = EditorPage::Add;
            self.home_editor.focus = 1;
        }
        self.layer = Layer::HomeEditor;
        self.dirty = true;
    }
    fn candidates(&self) -> Vec<Kind> {
        [
            Kind::Clock,
            Kind::Focus,
            Kind::Status,
            Kind::Trmnl,
            Kind::Apps,
            Kind::Settings,
        ]
        .into_iter()
        .chain(self.launcher.startup_apps().filter_map(|app| match app {
            AppId::User(id) => Some(Kind::Shortcut(id)),
            _ => None,
        }))
        .filter(|kind| self.home.position(*kind).is_none())
        .collect()
    }
    pub(super) fn home_editor_view(&mut self) -> SettingsView {
        let rows: Vec<(String, String)> = match self.home_editor.page {
            EditorPage::List => self
                .home
                .iter()
                .map(|w| {
                    (
                        self.home_name(w.kind),
                        if w.wide {
                            "Wide".into()
                        } else {
                            "Normal".into()
                        },
                    )
                })
                .chain([
                    (
                        String::from("Add widget"),
                        if self.home.len() >= MAX_WIDGETS {
                            "Full — remove a widget first".into()
                        } else {
                            String::new()
                        },
                    ),
                    (String::from("Reset layout"), String::new()),
                ])
                .collect(),
            EditorPage::Edit(index) => {
                let size = self
                    .home
                    .get(index)
                    .map_or("Normal", |w| if w.wide { "Wide" } else { "Normal" });
                vec![
                    ("Move up".into(), String::new()),
                    ("Move down".into(), String::new()),
                    ("Change size".into(), size.into()),
                    ("Remove widget".into(), String::new()),
                ]
            }
            EditorPage::Add => self
                .candidates()
                .into_iter()
                .map(|k| (self.home_name(k), String::new()))
                .collect(),
        };
        let count = rows.len();
        let start = self.home_editor.focus.saturating_sub(1) / 6 * 6;
        let entries = rows
            .into_iter()
            .enumerate()
            .skip(start)
            .take(6)
            .map(|(i, (label, detail))| row(i + 1, &label, &detail))
            .collect();
        self.home_editor.armed = !self.home_editor.saving;
        SettingsView {
            title: "Home screen".into(),
            label: match self.home_editor.page {
                EditorPage::List => "Widgets",
                EditorPage::Edit(_) => "Edit widget",
                EditorPage::Add => "Add widget",
            }
            .into(),
            status: if self.home_editor.saving {
                "Saving…"
            } else if count == 0 {
                "No widgets available"
            } else {
                "Use the touchbar to arrange Home."
            }
            .into(),
            focus: self.home_editor.focus as i32,
            compact: true,
            controls: vec![row(0, "Back", "")],
            entries,
            ..SettingsView::default()
        }
    }
    pub(super) fn home_editor_input(&mut self, input: Input) -> Effect {
        let count = match self.home_editor.page {
            EditorPage::List => self.home.len() + 2,
            EditorPage::Edit(_) => 4,
            EditorPage::Add => self.candidates().len(),
        };
        let direction = match input {
            Input::Touch(Zone::Left) => -1,
            Input::Touch(Zone::Right) => 1,
            Input::Move(d) | Input::Vertical(d) | Input::Group(d) | Input::Page(d) => d.signum(),
            _ => 0,
        };
        if direction != 0 {
            self.home_editor.focus =
                (self.home_editor.focus as i32 + direction).rem_euclid((count + 1) as i32) as usize;
            self.home_editor.armed = false;
            self.dirty = true;
            return Effect::None;
        }
        if input == Input::Back
            || input == Input::Connectivity
            || (input.activates() && self.home_editor.armed && self.home_editor.focus == 0)
        {
            match self.home_editor.page {
                EditorPage::List | EditorPage::Add if self.home_editor.from_home => {
                    self.layer = Layer::Foreground;
                }
                EditorPage::List => self.layer = Layer::SETTINGS,
                _ => {
                    self.home_editor.page = EditorPage::List;
                    self.home_editor.focus = 0;
                }
            }
            self.home_editor.armed = false;
            self.dirty = true;
            return Effect::None;
        }
        if !input.activates() || !self.home_editor.armed || self.home_editor.focus == 0 {
            return Effect::None;
        }
        let selection = self.home_editor.focus - 1;
        let mut layout = self.home;
        let changed = match self.home_editor.page {
            EditorPage::List if selection < self.home.len() => {
                self.home_editor.page = EditorPage::Edit(selection);
                self.home_editor.focus = 0;
                false
            }
            EditorPage::List if selection == self.home.len() => {
                if self.home.len() < MAX_WIDGETS {
                    self.home_editor.page = EditorPage::Add;
                    self.home_editor.focus = 0;
                }
                false
            }
            EditorPage::List => {
                layout.reset();
                true
            }
            EditorPage::Add => {
                let Some(kind) = self.candidates().get(selection).copied() else {
                    return Effect::None;
                };
                let changed = layout.add(kind);
                self.home_editor.page = EditorPage::List;
                self.home_editor.focus = 0;
                changed
            }
            EditorPage::Edit(index) => match selection {
                0 if index > 0 => {
                    let changed = layout.move_to(index, index - 1);
                    if changed {
                        self.home_editor.page = EditorPage::Edit(index - 1);
                    }
                    changed
                }
                1 if index + 1 < layout.len() => {
                    let changed = layout.move_to(index, index + 1);
                    if changed {
                        self.home_editor.page = EditorPage::Edit(index + 1);
                    }
                    changed
                }
                2 => layout.resize(index),
                3 => {
                    let changed = layout.remove(index);
                    self.home_editor.page = EditorPage::List;
                    self.home_editor.focus = 0;
                    changed
                }
                _ => false,
            },
        };
        self.home_editor.armed = false;
        self.dirty = true;
        if changed {
            self.home_editor.saving = true;
            Effect::SetHome(layout)
        } else {
            Effect::None
        }
    }
}
