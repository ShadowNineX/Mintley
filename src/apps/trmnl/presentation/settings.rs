use super::{Navigation, Shortcut, Trmnl};
use crate::trmnl::{
    PlayerCommand,
    account::{REFRESH_PRESETS, interval_label},
    special::Special,
    wire::{AccountStatus, Pairing, Source, Status},
};
use crate::views::{Control, SettingsView};
use mintley_api::native::{display::Rotation, touch::Zone};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SettingsPage {
    #[default]
    Menu,
    Source,
    Refresh,
    ImageRotation,
    Pairing,
    Special,
    ConfirmEmail,
    Device,
}

#[derive(Clone, Copy)]
enum Action {
    Open(SettingsPage),
    Source(Source),
    Interval(u32),
    Fullscreen,
    Background,
    Rotate(Rotation),
    Pair,
    Special(Special),
    ConnectWifi,
}

struct Row {
    label: String,
    detail: String,
    action: Option<Action>,
    current: bool,
}

impl Row {
    fn new(
        label: impl Into<String>,
        detail: impl Into<String>,
        action: impl Into<Option<Action>>,
    ) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            action: action.into(),
            current: false,
        }
    }

    fn choice(label: impl Into<String>, current: bool, action: impl Into<Option<Action>>) -> Self {
        Self {
            current,
            ..Self::new(label, if current { "Current" } else { "" }, action)
        }
    }
}

impl Trmnl {
    pub fn showing_device(&self) -> bool {
        self.page == SettingsPage::Device
    }

    pub fn open_settings(&mut self, from_player: bool) -> PlayerCommand {
        self.player_settings = from_player;
        self.page = SettingsPage::Menu;
        self.focus = 1;
        self.account = AccountStatus::Loading;
        if from_player {
            PlayerCommand::PauseForSettings
        } else {
            PlayerCommand::ReadSettings
        }
    }

    pub fn settings_input(&mut self, shortcut: Shortcut) -> Navigation {
        let direction = match shortcut {
            Shortcut::Touch(Zone::Left) => -1,
            Shortcut::Touch(Zone::Right) => 1,
            Shortcut::Move(delta)
            | Shortcut::Vertical(delta)
            | Shortcut::Group(delta)
            | Shortcut::Page(delta) => delta,
            Shortcut::Back | Shortcut::Connectivity => return self.back(),
            Shortcut::Select | Shortcut::Touch(Zone::Center) => return self.select(),
            _ => return Navigation::None,
        };
        if direction == 0 {
            return Navigation::None;
        }
        let rows = self.rows();
        let count = rows.len() as i32 + 1;
        // Row zero is always Back, even on an entirely read-only page.
        loop {
            self.focus = (self.focus as i32 + direction.signum()).rem_euclid(count) as usize;
            if self.focus == 0 || rows[self.focus - 1].action.is_some() {
                break;
            }
        }
        Navigation::None
    }

    pub(super) fn repair_focus(&mut self) {
        if self.focus > 0
            && self
                .rows()
                .get(self.focus - 1)
                .is_none_or(|row| row.action.is_none())
        {
            self.focus = 0;
        }
    }

    fn select(&mut self) -> Navigation {
        let Some(index) = self.focus.checked_sub(1) else {
            return self.back();
        };
        let Some(action) = self.rows().get(index).and_then(|row| row.action) else {
            return Navigation::None;
        };
        let command = match action {
            Action::Open(page) => {
                if self.page == SettingsPage::Menu {
                    self.menu_focus = self.focus;
                }
                self.page = page;
                let rows = self.rows();
                self.focus = rows
                    .iter()
                    .position(|row| row.current && row.action.is_some())
                    .or_else(|| rows.iter().position(|row| row.action.is_some()))
                    .map_or(0, |index| index + 1);
                match page {
                    SettingsPage::ConfirmEmail => {
                        self.focus = 0;
                        return Navigation::None;
                    }
                    SettingsPage::Pairing => PlayerCommand::Identity,
                    SettingsPage::Refresh | SettingsPage::Device
                        if self.source == Source::Cloud && self.wifi_online =>
                    {
                        self.account = AccountStatus::Loading;
                        self.focus = 0;
                        PlayerCommand::ReadSettings
                    }
                    _ => return Navigation::None,
                }
            }
            Action::Source(source) => PlayerCommand::Source(source),
            Action::Interval(seconds) => {
                self.account = AccountStatus::Loading;
                self.focus = 0;
                PlayerCommand::Interval(seconds)
            }
            Action::Fullscreen => PlayerCommand::Fullscreen(!self.fullscreen),
            Action::Background => PlayerCommand::Background(!self.background),
            Action::Rotate(rotation) => PlayerCommand::Rotate(rotation),
            Action::ConnectWifi => return Navigation::ConnectWifi,
            Action::Special(action) => {
                self.status = Status::Syncing;
                return Navigation::Special(action);
            }
            Action::Pair => {
                self.pairing = Pairing::Connecting;
                self.focus = 0;
                PlayerCommand::Pair
            }
        };
        Navigation::Command(command)
    }

    fn back(&mut self) -> Navigation {
        if self.page == SettingsPage::ConfirmEmail {
            self.page = SettingsPage::Special;
            self.focus = self.rows().len();
            return Navigation::None;
        }
        if self.page == SettingsPage::Menu {
            self.focus = 0;
            return Navigation::Back;
        }
        self.page = SettingsPage::Menu;
        self.focus = self.menu_focus.min(self.rows().len());
        Navigation::None
    }

    fn can_edit_interval(&self) -> bool {
        !matches!(self.account, AccountStatus::Loading)
            && match self.source {
                Source::Local => self.local_seconds.is_some(),
                Source::Cloud => self.device.is_some(),
                Source::Custom => false,
            }
    }

    fn interval(&self) -> Option<u32> {
        match self.source {
            Source::Local => self.local_seconds,
            Source::Cloud => self.device.as_ref().map(|device| device.refresh_seconds),
            Source::Custom => None,
        }
    }

    fn pairing_label(&self) -> &'static str {
        if self.status == Status::Unlinked {
            "Finish setup on TRMNL"
        } else if self.friendly_id.is_some() {
            "Paired"
        } else {
            "Device key saved"
        }
    }

    fn rows(&self) -> Vec<Row> {
        use Action::Open;
        let connect = || Row::new("Connect to Wi-Fi", "", Action::ConnectWifi);
        match self.page {
            SettingsPage::Menu => {
                let mut rows = vec![
                    Row::new("Source", self.source.title(), Open(SettingsPage::Source)),
                    Row::new(
                        "Refresh rate",
                        self.interval().map(interval_label).unwrap_or_default(),
                        Open(SettingsPage::Refresh),
                    ),
                    Row::new(
                        "Fullscreen",
                        if self.fullscreen { "On" } else { "Off" },
                        Action::Fullscreen,
                    ),
                    Row::new(
                        "Background refresh",
                        if self.background {
                            "On while awake"
                        } else {
                            "Off"
                        },
                        Action::Background,
                    ),
                    Row::new(
                        "Image rotation",
                        format!("{}°", self.rotation.degrees()),
                        Open(SettingsPage::ImageRotation),
                    ),
                ];
                if self.source == Source::Cloud {
                    rows.push(if self.pairing == Pairing::Linked {
                        Row::new(
                            "Device pairing",
                            self.pairing_label(),
                            Open(SettingsPage::Pairing),
                        )
                    } else {
                        Row::new("Pair with TRMNL", "", Open(SettingsPage::Pairing))
                    });
                    if self.player_settings && self.pairing == Pairing::Linked {
                        rows.push(Row::new(
                            "Special functions",
                            "Identify and more",
                            Open(SettingsPage::Special),
                        ));
                    }
                }
                rows.push(Row::new(
                    "Device information",
                    "",
                    Open(SettingsPage::Device),
                ));
                rows
            }
            SettingsPage::Source => Source::ALL
                .into_iter()
                .map(|source| {
                    Row::choice(
                        source.title(),
                        source == self.source,
                        Action::Source(source),
                    )
                })
                .collect(),
            SettingsPage::Refresh if self.source == Source::Cloud && !self.wifi_online => {
                vec![connect()]
            }
            SettingsPage::Refresh if self.source != Source::Custom => REFRESH_PRESETS
                .into_iter()
                .map(|seconds| {
                    Row::choice(
                        interval_label(seconds),
                        self.interval() == Some(seconds),
                        self.can_edit_interval()
                            .then_some(Action::Interval(seconds)),
                    )
                })
                .collect(),
            SettingsPage::Refresh => Vec::new(),
            SettingsPage::ImageRotation => Rotation::ALL
                .into_iter()
                .map(|rotation| {
                    Row::choice(
                        format!("{}°", rotation.degrees()),
                        rotation == self.rotation,
                        Action::Rotate(rotation),
                    )
                })
                .collect(),
            SettingsPage::Special | SettingsPage::ConfirmEmail
                if self.source != Source::Cloud || self.pairing != Pairing::Linked =>
            {
                Vec::new()
            }
            SettingsPage::Special | SettingsPage::ConfirmEmail if !self.wifi_online => {
                vec![connect()]
            }
            SettingsPage::Special => Special::ALL
                .into_iter()
                .map(|action| {
                    let detail = match action {
                        Special::Identify => "Show Friendly ID",
                        Special::RestartPlaylist => "Start from the first screen",
                        Special::GuestMode => "Use website preferences",
                        Special::SendToMe => "Email this screen",
                    };
                    let select = if action == Special::SendToMe {
                        Open(SettingsPage::ConfirmEmail)
                    } else {
                        Action::Special(action)
                    };
                    Row::new(action.label(), detail, select)
                })
                .collect(),
            SettingsPage::ConfirmEmail => vec![Row::new(
                "Send email",
                "",
                Action::Special(Special::SendToMe),
            )],
            SettingsPage::Pairing => vec![
                if self.pairing == Pairing::Linked {
                    Row::new("Device status", self.pairing_label(), None)
                } else if !self.wifi_online {
                    connect()
                } else {
                    Row::new(
                        "Pair with website",
                        "",
                        (self.pairing != Pairing::Connecting).then_some(Action::Pair),
                    )
                },
                Row::new(
                    "Device MAC address",
                    self.mac.as_deref().unwrap_or("Not shared"),
                    None,
                ),
                Row::new(
                    "Friendly ID",
                    self.friendly_id.as_deref().unwrap_or(match self.pairing {
                        Pairing::Connecting => "Looking up…",
                        Pairing::UnknownDevice => "Not recognized",
                        Pairing::Linked | Pairing::Unavailable => "Unavailable",
                        Pairing::Ready | Pairing::Offline => "Not paired",
                    }),
                    None,
                ),
            ],
            SettingsPage::Device => {
                if self.source == Source::Cloud
                    && self.wifi_online
                    && let Some(device) = &self.device
                    && matches!(self.account, AccountStatus::Ready | AccountStatus::Saved)
                {
                    let value = |text: &str| {
                        if text.trim().is_empty() {
                            "Not reported".to_owned()
                        } else {
                            text.to_owned()
                        }
                    };
                    let band = if device.wifi_band.trim().is_empty() {
                        "Not reported".to_owned()
                    } else {
                        format!("{} GHz", device.wifi_band)
                    };
                    return vec![
                        Row::new("Cloud device name", value(&device.name), None),
                        Row::new("Cloud model", value(&device.model), None),
                        Row::new("Reported firmware", value(&device.firmware), None),
                        Row::new("Reported Wi-Fi band", band, None),
                        Row::new("Last hardware check-in", value(&device.last_check_in), None),
                    ];
                }
                let mut rows = vec![Row::new("Playlist source", self.source.title(), None)];
                if self.source == Source::Cloud {
                    let pairing = match self.pairing {
                        Pairing::Linked => self.pairing_label(),
                        Pairing::Connecting => "Connecting…",
                        Pairing::Unavailable => "Unavailable",
                        _ => "Not paired",
                    };
                    rows.push(Row::new("Device pairing", pairing, None));
                    if !self.wifi_online {
                        rows.push(connect());
                    }
                } else if let Some(seconds) = self.interval() {
                    rows.push(Row::new("Refresh rate", interval_label(seconds), None));
                }
                rows
            }
        }
    }

    pub fn settings_view(&self, back_label: &str) -> SettingsView {
        let (title, label) = match self.page {
            SettingsPage::Menu => ("TRMNL", "Preferences"),
            SettingsPage::Source => ("Playlist source", "Sources"),
            SettingsPage::Refresh => ("Refresh rate", "Intervals"),
            SettingsPage::ImageRotation => ("Image rotation", "Angle"),
            SettingsPage::Pairing if self.pairing == Pairing::Linked => {
                ("Device pairing", "TRMNL Cloud")
            }
            SettingsPage::Pairing => ("Pair with TRMNL", "Device registration"),
            SettingsPage::Special => ("Special functions", "TRMNL Cloud"),
            SettingsPage::ConfirmEmail => ("Send to me", "Confirm"),
            SettingsPage::Device => ("Device information", "This device"),
        };
        let (status, empty) = match (self.page, self.source, self.account) {
            (SettingsPage::Pairing, _, _) if self.pairing == Pairing::Linked => (
                if self.status == Status::Unlinked {
                    "Add this Friendly ID to your TRMNL account."
                } else if !self.wifi_online {
                    "Pairing saved. Connect to Wi-Fi to sync your playlist."
                } else {
                    "Pairing saved on this device."
                },
                "",
            ),
            (SettingsPage::Special | SettingsPage::ConfirmEmail, _, _) if !self.wifi_online => {
                ("Connect to Wi-Fi to use TRMNL Cloud.", "")
            }
            (SettingsPage::Special, _, _) => (
                "Choose an action for this device.",
                "Pair with TRMNL first.",
            ),
            (SettingsPage::ConfirmEmail, _, _) => (
                "Email the current screen to your TRMNL account address?",
                "Pair with TRMNL first.",
            ),
            (SettingsPage::Pairing, _, _) if !self.wifi_online => {
                ("Connect to Wi-Fi to pair with the website.", "")
            }
            (SettingsPage::Refresh | SettingsPage::Device, Source::Cloud, _)
                if !self.wifi_online =>
            {
                ("Connect to Wi-Fi to sync with TRMNL.", "")
            }
            (SettingsPage::Pairing, _, _) => (
                match self.pairing {
                    Pairing::Ready => "Select Pair with website to retrieve your Friendly ID.",
                    Pairing::Connecting => "Looking up your device…",
                    Pairing::UnknownDevice => {
                        "TRMNL doesn’t recognize this MAC. Check the device on TRMNL."
                    }
                    Pairing::Linked => "Device key saved.",
                    Pairing::Offline => "Connect to Wi-Fi before pairing.",
                    Pairing::Unavailable => "Couldn’t save or confirm this pairing.",
                },
                "",
            ),
            (SettingsPage::Refresh, Source::Custom, _) => {
                ("Custom server", "The server sets the next refresh time.")
            }
            (SettingsPage::Device, Source::Local | Source::Custom, _) => ("", ""),
            (SettingsPage::Device, _, AccountStatus::Restricted) => (
                "Allow Internet in Settings → Apps → TRMNL to sync account details.",
                "",
            ),
            (SettingsPage::Device, _, AccountStatus::Loading) => {
                ("Loading TRMNL account details…", "")
            }
            (SettingsPage::Device, _, AccountStatus::Failed) => (
                "Couldn’t load account details. Reopen this page to retry.",
                "",
            ),
            (SettingsPage::Device, _, AccountStatus::Setup) => (
                "Cloud details need optional account sync. Playlist pairing is separate.",
                "",
            ),
            (SettingsPage::Device, _, AccountStatus::Ready | AccountStatus::Saved) => ("", ""),
            (SettingsPage::Refresh, Source::Cloud, AccountStatus::Setup) => (
                "Change the interval on TRMNL or enable optional account sync.",
                "",
            ),
            (_, _, AccountStatus::Loading) => ("Loading…", ""),
            (_, _, AccountStatus::Saved) => ("Saved", ""),
            (_, _, AccountStatus::Offline) => ("Connect to Wi-Fi to sync with TRMNL.", ""),
            (_, _, AccountStatus::Failed) => ("Couldn’t confirm the change. Try again.", ""),
            (_, _, AccountStatus::Restricted) => {
                ("Allow Internet in Settings → Apps → TRMNL to sync.", "")
            }
            _ => ("", ""),
        };
        let entries = self
            .rows()
            .into_iter()
            .enumerate()
            .map(|(index, row)| Control {
                label: row.label,
                detail: row.detail,
                enabled: row.action.is_some(),
                action: index as i32 + 1,
                ..Control::default()
            })
            .collect();
        SettingsView {
            title: title.into(),
            status: status.into(),
            label: label.into(),
            empty: empty.into(),
            compact: true,
            focus: self.focus as i32,
            controls: vec![Control {
                label: match self.page {
                    SettingsPage::Menu => back_label,
                    SettingsPage::ConfirmEmail => "Cancel",
                    _ => "Back to TRMNL",
                }
                .into(),
                enabled: true,
                ..Control::default()
            }],
            entries,
            ..SettingsView::default()
        }
    }
}
