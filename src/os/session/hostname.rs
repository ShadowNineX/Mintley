use mintley_api::native::{
    hostname::Hostname,
    keyboard::{Key, Label, ROW_COUNT},
    navigation::NavigationInput as Input,
    settings::Update,
    touch::Zone,
};

use super::{Effect, Layer, Session};
use crate::{
    apps::views::{Control, KeyRow, SettingsView},
    os::keyboard::Keyboard,
};

pub(super) struct Editor {
    keyboard: Keyboard,
    problem: &'static str,
    saving: bool,
}

impl Editor {
    fn new(name: &str) -> Self {
        let mut keyboard = Keyboard::default();
        for ch in name.chars() {
            keyboard.type_char(ch);
        }
        Self {
            keyboard,
            problem: "",
            saving: false,
        }
    }

    fn text(&self) -> &str {
        core::str::from_utf8(self.keyboard.password()).unwrap()
    }

    fn push(&mut self, ch: char) {
        if ch.is_ascii_alphanumeric() || matches!(ch, ' ' | '-') {
            if self.text().len() < Hostname::MAX_BYTES {
                self.keyboard.type_char(ch);
                self.problem = "";
            } else {
                self.problem = "Use up to 26 characters";
            }
        } else {
            self.problem = "Use letters, numbers, spaces and hyphens";
        }
    }

    pub(super) fn view(&self) -> SettingsView {
        let state = self.keyboard.state();
        let keys = (0..ROW_COUNT)
            .map(|row| KeyRow {
                keys: (0..state.row_len(row))
                    .filter_map(|column| {
                        let action = state.action_at(row, column)?;
                        let label = match state.key(action)? {
                            Key::Connect => "Save".into(),
                            Key::Layout => "Reset".into(),
                            _ => match state.label(action)? {
                                Label::Text(text) => text.into(),
                                Label::Character(ch) => ch.to_string(),
                            },
                        };
                        Some(Control {
                            label,
                            enabled: !self.saving,
                            action,
                            ..Control::default()
                        })
                    })
                    .collect(),
            })
            .collect();
        SettingsView {
            title: "Hostname".into(),
            label: "Device name".into(),
            status: if self.saving {
                "Saving…"
            } else if self.problem.is_empty() {
                "Used for Wi-Fi and Bluetooth"
            } else {
                self.problem
            }
            .into(),
            mask: self.text().into(),
            keyboard: true,
            keys,
            focus: state.focus,
            ..SettingsView::default()
        }
    }
}

impl Session {
    pub fn hostname_saved(&mut self, name: Hostname) {
        self.settings_report(Update::Hostname(name));
        if self
            .hostname_editor
            .as_ref()
            .is_some_and(|editor| editor.saving)
        {
            self.hostname_editor = None;
            self.layer = Layer::SETTINGS;
        }
        self.dirty = true;
    }

    pub fn hostname_save_failed(&mut self) {
        if let Some(editor) = &mut self.hostname_editor {
            editor.saving = false;
            editor.problem = "Couldn’t save the hostname";
            self.dirty = true;
        }
    }

    pub(super) fn open_hostname_editor(&mut self) {
        self.hostname_editor = Some(Editor::new(&self.settings().hostname));
        self.layer = Layer::Hostname;
        self.dirty = true;
    }

    pub(super) fn hostname_input(&mut self, input: Input) -> Effect {
        let Some(editor) = self.hostname_editor.as_mut() else {
            self.layer = Layer::SETTINGS;
            self.dirty = true;
            return Effect::None;
        };
        if editor.saving {
            return Effect::None;
        }
        self.dirty = true;
        match input {
            Input::Back | Input::Connectivity => {
                self.hostname_editor = None;
                self.layer = Layer::SETTINGS;
            }
            Input::Touch(Zone::Left) => editor.keyboard.move_focus(-1),
            Input::Touch(Zone::Right) => editor.keyboard.move_focus(1),
            Input::Move(delta) => editor.keyboard.move_focus(delta),
            Input::Group(delta) | Input::Page(delta) | Input::Vertical(delta) => {
                editor.keyboard.move_row(delta);
            }
            Input::Character(ch) => editor.push(ch),
            Input::Delete => {
                editor.keyboard.delete();
                editor.problem = "";
            }
            Input::Select => match editor.keyboard.state().key(editor.keyboard.state().focus) {
                Some(Key::Connect) => {
                    if let Some(name) = Hostname::parse(editor.text()) {
                        editor.saving = true;
                        return Effect::SetHostname(name);
                    }
                    editor.problem = "Start and end with a letter or number";
                }
                Some(Key::Cancel) => {
                    self.hostname_editor = None;
                    self.layer = Layer::SETTINGS;
                }
                Some(Key::Layout) => {
                    let name = self
                        .model
                        .map_or_else(Hostname::default, Hostname::for_device);
                    *editor = Editor::new(name.display());
                }
                Some(Key::Character(ch)) => editor.push(ch),
                _ => {
                    editor.keyboard.select();
                }
            },
            _ => {}
        }
        Effect::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focus_save(session: &mut Session) {
        let editor = session.hostname_editor.as_mut().unwrap();
        let position = (0..ROW_COUNT)
            .flat_map(|row| (0..editor.keyboard.state().row_len(row)).map(move |col| (row, col)))
            .find_map(|(row, col)| {
                let state = editor.keyboard.state();
                let action = state.action_at(row, col)?;
                matches!(state.key(action), Some(Key::Connect)).then_some((row, col))
            })
            .unwrap();
        use mintley_api::native::keyboard::COLUMNS;
        let current = editor.keyboard.state().focus as usize;
        editor
            .keyboard
            .move_row(position.0 as i32 - (current / COLUMNS) as i32);
        let column = editor.keyboard.state().focus as usize % COLUMNS;
        editor
            .keyboard
            .move_focus(position.1 as i32 - column as i32);
    }

    #[test]
    fn editor_applies_a_name_only_after_storage_acknowledgment() {
        let mut session = Session::on_device("TRMNL X");
        session.open_hostname_editor();
        assert!(session.typing());
        assert_eq!(
            session.hostname_editor.as_ref().unwrap().text(),
            "TRMNL X Mintley"
        );
        for _ in 0..15 {
            let _ = session.input(Input::Delete);
        }
        let _ = session.input(Input::Character('_'));
        assert_eq!(session.hostname_editor.as_ref().unwrap().text(), "");
        for ch in "Desk Display".chars() {
            let _ = session.input(Input::Character(ch));
        }
        focus_save(&mut session);
        let requested = session.input(Input::Select);
        let expected = Hostname::parse("Desk Display").unwrap();
        assert_eq!(requested, Effect::SetHostname(expected.clone()));
        assert_eq!(session.settings().hostname, "TRMNL X Mintley");
        session.hostname_save_failed();
        let editor = session.hostname_editor.as_ref().unwrap();
        assert_eq!(editor.text(), "Desk Display");
        assert!(!editor.saving);
        assert_eq!(
            session.input(Input::Select),
            Effect::SetHostname(expected.clone())
        );
        session.hostname_saved(expected);
        assert_eq!(session.settings().hostname, "Desk Display");
        assert!(session.hostname_editor.is_none());
    }
}
