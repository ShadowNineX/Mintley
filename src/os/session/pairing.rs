use crate::{
    apps::settings::Command,
    os::{navigation::NavigationInput as Input, touch::Zone},
    ui::{AppView, Screen},
};

use super::{Effect, Layer, Session};

pub(super) struct Pairing {
    id: u32,
    stage: Stage,
}

enum Stage {
    Waiting(String),
    Compare { number: u32, shown: bool },
    Finishing,
}

impl Pairing {
    pub(super) fn needs_confirmation(&self) -> bool {
        matches!(self.stage, Stage::Compare { shown: false, .. })
    }

    pub(super) fn disarm(&mut self) {
        if let Stage::Compare { shown, .. } = &mut self.stage {
            *shown = false;
        }
    }

    pub(super) fn screen(&mut self) -> Screen<'_> {
        let (title, message, controls) = match &mut self.stage {
            Stage::Waiting(hint) => ("Pair a device".into(), hint.as_str(), ["Cancel", "", ""]),
            Stage::Compare { number, shown } => {
                *shown = true;
                (
                    format!("{number:06}"),
                    "Pair only if this number matches the other device.",
                    ["Cancel", "", "Pair"],
                )
            }
            Stage::Finishing => (
                "Pairing…".into(),
                "Waiting for the other device.",
                ["Cancel", "", ""],
            ),
        };
        Screen::App(AppView {
            title,
            message,
            bitmap: None,
            fullscreen: false,
            controls,
        })
    }
}

impl Session {
    pub(super) fn open_pairing(&mut self) -> Effect {
        let Some(id) = self.last_pairing_id.checked_add(1) else {
            return Effect::None;
        };
        self.last_pairing_id = id;
        self.pairing = Some(Pairing {
            id,
            stage: Stage::Waiting(format!(
                "Choose {} on the other device to start pairing.",
                self.settings().hostname,
            )),
        });
        self.layer = Layer::Pairing;
        self.presented = None;
        self.dirty = true;
        Effect::Radio(Command::StartPairing(id))
    }

    pub(super) fn pairing_number(&mut self, id: u32, number: u32) {
        if self.asleep || self.layer != Layer::Pairing || number > 999_999 {
            return;
        }
        if let Some(pairing) = &mut self.pairing
            && pairing.id == id
            && matches!(pairing.stage, Stage::Waiting(_))
        {
            pairing.stage = Stage::Compare {
                number,
                shown: false,
            };
            self.presented = None;
            self.dirty = true;
        }
    }

    pub(super) fn pairing_ended(&mut self, id: u32) {
        if self
            .pairing
            .as_ref()
            .is_some_and(|pairing| pairing.id == id)
        {
            self.dismiss_bluetooth_prompt();
        }
    }

    pub(super) fn dismiss_bluetooth_prompt(&mut self) {
        self.pairing = None;
        if matches!(self.layer, Layer::Pairing | Layer::ConfirmForgetPairings) {
            self.layer = Layer::SETTINGS;
            self.presented = None;
            self.dirty = true;
        }
    }

    pub(super) fn pairing_input(&mut self, input: Input) -> Effect {
        let Some(pairing) = &mut self.pairing else {
            return Effect::None;
        };
        let id = pairing.id;
        if input.goes_back() || input == Input::Connectivity {
            let command = if matches!(pairing.stage, Stage::Compare { .. }) {
                Command::AnswerPairing(id, false)
            } else {
                Command::CancelPairing(id)
            };
            self.dismiss_bluetooth_prompt();
            return Effect::Radio(command);
        }
        if matches!(input, Input::Touch(Zone::Right) | Input::Select)
            && matches!(pairing.stage, Stage::Compare { shown: true, .. })
        {
            pairing.stage = Stage::Finishing;
            self.presented = None;
            self.dirty = true;
            return Effect::Radio(Command::AnswerPairing(id, true));
        }
        Effect::None
    }

    pub(super) fn forget_pairings_input(&mut self, input: Input) -> Effect {
        if input.goes_back() || input == Input::Connectivity {
            self.dismiss_bluetooth_prompt();
        } else if matches!(input, Input::Touch(Zone::Right) | Input::Select)
            && self.presented == Some((self.scene, self.layer))
        {
            self.dismiss_bluetooth_prompt();
            return Effect::Radio(Command::ForgetPairings);
        }
        Effect::None
    }
}
