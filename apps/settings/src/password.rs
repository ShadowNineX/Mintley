use mintley_core::keyboard::{Label, ROW_COUNT, State};
use mintley_ui::{KeyRow, SettingsView};

use super::control;

pub(super) struct Password {
    pub(super) id: String,
    name: String,
    pub(super) state: Option<State>,
    pub(super) layout_error: bool,
}

impl Password {
    pub(super) fn new(id: String, name: String) -> Self {
        Self {
            id,
            name,
            state: None,
            layout_error: false,
        }
    }

    pub(super) fn view(&self) -> SettingsView {
        let Some(state) = self.state else {
            return SettingsView {
                title: "Join Wi-Fi".into(),
                status: if self.layout_error {
                    "Couldn’t save keyboard layout"
                } else {
                    "Opening keyboard…"
                }
                .into(),
                keyboard: true,
                ..SettingsView::default()
            };
        };
        let keys = (0..ROW_COUNT)
            .map(|row| KeyRow {
                keys: (0..state.row_len(row))
                    .filter_map(|column| {
                        let action = state.action_at(row, column)?;
                        Some(match state.label(action)? {
                            Label::Text(label) => control(action, label, "", true),
                            Label::Character(c) => control(action, &c.to_string(), "", true),
                        })
                    })
                    .collect::<Vec<_>>()
                    .as_slice()
                    .into(),
            })
            .collect();
        SettingsView {
            title: "Join Wi-Fi".into(),
            status: if self.layout_error {
                "Couldn’t save keyboard layout"
            } else if state.invalid {
                "Enter at least 8 UTF-8 bytes"
            } else {
                &self.name
            }
            .into(),
            mask: "*".repeat(state.len).into(),
            focus: state.focus,
            keyboard: true,
            keys,
            ..SettingsView::default()
        }
    }
}
