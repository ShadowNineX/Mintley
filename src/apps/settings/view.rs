use crate::views::{Control, SettingsView};

use super::{
    APP_SETTINGS, BACK, BLE, DISCONNECT, FIRST_RESULT, FORGET, FORGET_PAIRINGS, HOSTNAME,
    PAGE_SIZE, PAIR, POWER, Phase, Radio, SCAN, STORAGE, SYSTEM, Settings, WIFI,
};
use mintley_api::native::{apps::AppId, ssh};

impl Settings {
    pub(super) fn menu_controls(&self) -> Vec<Control> {
        let (wifi, bluetooth) = self.radio_summaries();
        let mut controls = vec![
            control(WIFI, "Wi-Fi", &wifi, self.available),
            control(BLE, "Bluetooth LE", &bluetooth, self.available),
        ];
        controls.extend(AppId::SYSTEM.iter().enumerate().filter_map(|(index, app)| {
            let label = app.settings_title()?;
            Some(control(
                APP_SETTINGS + index as i32,
                label,
                "",
                self.available,
            ))
        }));
        controls.push(control(
            STORAGE,
            "Storage & memory",
            &self.storage_summary(),
            self.available,
        ));
        controls.push(Control {
            toggle: true,
            checked: self.navigation_hidden,
            ..control(
                super::NAVIGATION,
                "Hide navigation bar",
                "Touchbar gestures stay active",
                true,
            )
        });
        if self.flash_mode {
            controls.push(control(SYSTEM, "System", "Enter flash mode", true));
        }
        controls.push(control(super::APPS, "Apps", "Permissions", true));
        controls.push(control(
            super::STARTUP,
            "Start on",
            &self.startup_label,
            true,
        ));
        controls.push(control(
            super::HOME_SCREEN,
            "Home screen",
            "Arrange widgets",
            true,
        ));
        let ssh_detail = match self.ssh_state {
            ssh::State::Off => "Off",
            ssh::State::Starting => "Starting…",
            ssh::State::On => "On until restart",
            ssh::State::Stopping => "Stopping…",
            ssh::State::NeedsKey => "Set up first-login password",
            ssh::State::Failed => "Couldn’t start; select to retry",
        };
        controls.push(Control {
            toggle: true,
            checked: matches!(self.ssh_state, ssh::State::Starting | ssh::State::On),
            ..control(
                super::SSH,
                "Remote shell (SSH)",
                if self.available {
                    ssh_detail
                } else {
                    "Available on device"
                },
                self.available && self.ssh_state != ssh::State::Stopping,
            )
        });
        let reset_ready =
            self.available && matches!(self.ssh_state, ssh::State::Off | ssh::State::NeedsKey);
        controls.push(control(
            super::SSH_RESET,
            "Reset SSH password",
            if reset_ready {
                "Requires local confirmation"
            } else {
                "Stop SSH first"
            },
            reset_ready,
        ));
        controls.push(control(
            super::TIME_FORMAT,
            "Time format",
            if self.twelve_hour {
                "12-hour"
            } else {
                "24-hour"
            },
            true,
        ));
        controls.push(control(HOSTNAME, "Hostname", &self.hostname, true));
        controls.push(control(BACK, "Back", "", true));
        controls
    }

    pub fn view(&self) -> SettingsView {
        if let Some(password) = &self.password {
            return password.view();
        }
        if self.in_menu {
            let controls = self.menu_controls();
            // Keep Back with the final group of settings. The compact menu
            // layout has room for a seventh row when the group is full.
            let pages = (controls.len() - 1).div_ceil(PAGE_SIZE).max(1);
            let index = controls
                .iter()
                .position(|row| row.action == self.focus)
                .unwrap_or(0);
            let page = (index / PAGE_SIZE).min(pages - 1);
            return SettingsView {
                title: "Settings".into(),
                status: if pages > 1 {
                    format!("Page {} of {pages}", page + 1)
                } else {
                    String::new()
                },
                menu: true,
                focus: self.focus,
                controls: controls
                    .into_iter()
                    .skip(page * PAGE_SIZE)
                    .take(PAGE_SIZE + usize::from(page + 1 == pages))
                    .collect(),
                ..SettingsView::default()
            };
        }
        let network = self.network(self.radio);
        let pages = self.visible_results().len().div_ceil(PAGE_SIZE);
        let browsable = self.browsable_result_count() > 0;
        let empty = match network.phase {
            Phase::Connected if self.radio == Radio::Wifi => {
                "Disconnect to scan for other networks."
            }
            Phase::Connecting => "Waiting for a connection…",
            Phase::Scanning => "Looking for nearby signals…",
            Phase::Ready => "No results found. Try scanning again.",
            _ => "Scan to see available networks and devices.",
        };
        SettingsView {
            title: self.radio.title().into(),
            status: if !self.available {
                "Wireless uses the ESP firmware".into()
            } else {
                network.status()
            },
            label: if network.off {
                ""
            } else if self.radio == Radio::Wifi {
                "Available networks"
            } else {
                "Nearby devices"
            }
            .into(),
            empty: if network.off {
                format!("Turn on {} to scan and connect.", self.radio.title())
            } else if self.available {
                empty.into()
            } else {
                "".into()
            },
            page: if pages > 1 {
                format!("Page {} of {pages}", self.page + 1)
            } else {
                "".into()
            },
            focus: self.focus,
            controls: self
                .radio_actions()
                .map(|action| match action {
                    BACK => control(BACK, "Back to Settings", "", true),
                    POWER => Control {
                        toggle: true,
                        checked: !network.off,
                        ..control(
                            POWER,
                            self.radio.title(),
                            if network.off { "Off" } else { "On" },
                            true,
                        )
                    },
                    SCAN => control(SCAN, "Scan", "", true),
                    PAIR => control(PAIR, "Pair a device", "", true),
                    FORGET_PAIRINGS => {
                        control(FORGET_PAIRINGS, "Forget Bluetooth pairings", "", true)
                    }
                    DISCONNECT => control(DISCONNECT, "Disconnect", "", true),
                    FORGET => control(
                        FORGET,
                        if self.confirm_forget {
                            "Select again to forget"
                        } else {
                            "Forget saved network"
                        },
                        if network.phase == Phase::Connected {
                            "Keep current connection"
                        } else {
                            "Stop automatic reconnection"
                        },
                        true,
                    ),
                    _ => unreachable!(),
                })
                .collect(),
            entries: self
                .page_entries()
                .enumerate()
                .map(|(index, entry)| {
                    let unnamed_ble = self.radio == Radio::Ble && entry.name.is_empty();
                    let label = if !entry.name.is_empty() {
                        &entry.name
                    } else if unnamed_ble {
                        "Unnamed device"
                    } else {
                        "Unnamed network"
                    };
                    let kind = match self.radio {
                        Radio::Wifi if entry.protected => "Secured",
                        Radio::Wifi => "Open",
                        Radio::Ble if entry.connectable => "Connectable",
                        Radio::Ble => "Broadcast only",
                    };
                    let reading = format!("{kind} / {} dBm", entry.rssi);
                    let detail = if unnamed_ble && let Some(suffix) = entry.id.get(6..12) {
                        format!("…{} · {reading}", suffix.to_ascii_uppercase())
                    } else {
                        reading
                    };
                    control(FIRST_RESULT + index as i32, label, &detail, browsable)
                })
                .collect(),
            ..SettingsView::default()
        }
    }
}

pub(super) fn control(action: i32, label: &str, detail: &str, enabled: bool) -> Control {
    Control {
        label: label.into(),
        detail: detail.into(),
        enabled,
        action,
        ..Control::default()
    }
}
