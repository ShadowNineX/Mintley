use super::{Item, Radio};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    Scanning,
    Ready,
    Connecting,
    Connected,
    Error,
}

impl Phase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle | Self::Ready => "Disconnected",
            Self::Scanning => "Scanning…",
            Self::Connecting => "Connecting…",
            Self::Connected => "Connected",
            Self::Error => "Couldn’t complete the request",
        }
    }
}

#[derive(Default)]
pub struct Network {
    pub off: bool,
    pub power_notice: String,
    pub entries: Vec<Item>,
    pub phase: Phase,
    pub detail: String,
    pub selected_name: Option<String>,
}

impl Network {
    pub fn update_entry(&mut self, radio: Radio, mut item: Item) -> bool {
        if let Some(previous) = self.entries.iter_mut().find(|entry| entry.id == item.id) {
            // BLE advertisement and scan response may carry different fields.
            if radio == Radio::Ble {
                if item.name.is_empty() {
                    item.name.clone_from(&previous.name);
                }
                item.connectable |= previous.connectable;
            }
            if *previous == item {
                return false;
            }
            *previous = item;
        } else if self.entries.len() < 96 {
            self.entries.push(item);
        } else {
            return false;
        }
        true
    }

    pub fn scan_allowed(&self) -> bool {
        !self.off && matches!(self.phase, Phase::Idle | Phase::Ready | Phase::Error)
    }

    pub fn disconnect_allowed(&self) -> bool {
        matches!(self.phase, Phase::Connecting | Phase::Connected)
    }

    pub fn status(&self) -> String {
        if !self.power_notice.is_empty() {
            return self.power_notice.clone();
        }
        if self.off {
            return "Off".into();
        }
        let status = self.phase.label();
        match (
            self.phase,
            self.selected_name.as_deref(),
            self.detail.as_str(),
        ) {
            (Phase::Connected, Some(name), "") => format!("Connected to {name}"),
            (Phase::Connected, Some(name), detail) => format!("Connected to {name} ({detail})"),
            (Phase::Connecting, Some(name), _) => format!("Connecting to {name}…"),
            (_, _, "") => status.into(),
            (_, _, detail) => format!("{status} - {detail}"),
        }
    }
}
