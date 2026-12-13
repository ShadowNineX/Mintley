use crate::ui::{Control, SettingsView};

use super::{
    APP_SETTINGS, BACK, BLE, DISCONNECT, FIRST_RESULT, FORGET, NEXT, PAGE_SIZE, POWER, PREVIOUS,
    Phase, Radio, SCAN, SYSTEM, Settings, WIFI,
};
use crate::os::apps::AppId;
use crate::os::resources::{Capacity, Resources};

fn resource_summary(resources: Resources) -> String {
    fn amount(Capacity { free, total }: Capacity) -> String {
        if total == 0 || free > total {
            return "—".into();
        }
        if total < 1024 * 1024 {
            return format!("{}/{} KiB", free / 1024, total / 1024);
        }
        let mib = |bytes: u64| bytes as f32 / (1024.0 * 1024.0);
        format!("{:.1}/{:.1} MiB", mib(free), mib(total))
    }
    format!(
        "Free    RAM {}    PSRAM {}    Storage {}",
        amount(resources.ram),
        amount(resources.psram),
        amount(resources.storage)
    )
}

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
        if self.flash_mode {
            controls.push(control(SYSTEM, "System", "Enter flash mode", true));
        }
        controls.push(control(BACK, "Back", "", true));
        controls
    }

    pub fn view(&self) -> SettingsView {
        if let Some(password) = &self.password {
            return password.view();
        }
        if self.in_menu {
            return SettingsView {
                title: "Settings".into(),
                status: self
                    .resources
                    .map(resource_summary)
                    .unwrap_or_default()
                    .into(),
                menu: true,
                focus: self.focus,
                controls: self.menu_controls(),
                ..SettingsView::default()
            };
        }
        let network = self.network(self.radio);
        let count = network.entries.len();
        let pages = count.div_ceil(PAGE_SIZE);
        let empty = match network.phase {
            Phase::Scanning => "Looking for nearby signals…",
            Phase::Ready => "No results found. Try scanning again.",
            _ => "Scan to see available networks and devices.",
        };
        SettingsView {
            title: self.radio.title().into(),
            status: if self.available {
                network.status().into()
            } else {
                "Wireless uses the ESP firmware".into()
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
                format!("Turn on {} to scan and connect.", self.radio.title()).into()
            } else if self.available {
                empty.into()
            } else {
                "".into()
            },
            page: if pages > 1 {
                format!("Page {} of {pages}", self.page + 1).into()
            } else {
                "".into()
            },
            focus: self.focus,
            controls: {
                let mut controls = vec![control(BACK, "Back to Settings", "", true)];
                if self.available {
                    controls.push(Control {
                        toggle: true,
                        checked: !network.off,
                        ..control(
                            POWER,
                            self.radio.title(),
                            if network.off { "Off" } else { "On" },
                            true,
                        )
                    });
                }
                if self.available && network.scan_allowed() {
                    controls.push(control(SCAN, "Scan", "", true));
                }
                if self.available && network.disconnect_allowed() {
                    controls.push(control(DISCONNECT, "Disconnect", "", true));
                }
                if self.available && self.radio == Radio::Wifi && self.wifi_saved {
                    let label = if self.confirm_forget {
                        "Select again to forget"
                    } else {
                        "Forget saved network"
                    };
                    let detail = if network.phase == Phase::Connected {
                        "Keep current connection"
                    } else {
                        "Stop automatic reconnection"
                    };
                    controls.push(control(FORGET, label, detail, true));
                }
                if pages > 1 {
                    controls.push(control(PREVIOUS, "Previous page", "", self.page > 0));
                    controls.push(control(NEXT, "Next page", "", self.page + 1 < pages));
                }
                controls
            },
            entries: self
                .page_entries()
                .enumerate()
                .map(|(index, entry)| {
                    let label = if !entry.name.is_empty() {
                        entry.name.clone()
                    } else if self.radio == Radio::Ble {
                        entry.id.as_bytes()[..12]
                            .chunks(2)
                            .map(|part| std::str::from_utf8(part).unwrap())
                            .collect::<Vec<_>>()
                            .join(":")
                    } else {
                        "Unnamed network".into()
                    };
                    let kind = match self.radio {
                        Radio::Wifi if entry.protected => "Secured",
                        Radio::Wifi => "Open",
                        Radio::Ble if entry.connectable => "Connectable",
                        Radio::Ble => "Broadcast only",
                    };
                    control(
                        FIRST_RESULT + index as i32,
                        &label,
                        &format!("{kind} / {} dBm", entry.rssi),
                        self.available && network.scan_allowed() && entry.connectable,
                    )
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
