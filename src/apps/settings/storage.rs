use super::Settings;
use crate::os::resources::Capacity;
use crate::ui::{SettingsView, Usage};

fn size(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = KIB * 1024;
    if bytes >= MIB {
        format!("{:.1} MiB", bytes as f32 / MIB as f32)
    } else if bytes >= KIB {
        format!("{} KiB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn usage(Capacity { free, total }: Capacity) -> Usage {
    if total == 0 || free > total {
        return Usage {
            amount: "Unavailable".into(),
            ..Usage::default()
        };
    }
    let used = total - free;
    let percent = u128::from(used) * 100 / u128::from(total);
    let label = if percent == 0 && used > 0 {
        "<1% used".to_owned()
    } else {
        format!("{percent}% used")
    };
    Usage {
        amount: format!("{} used of {}", size(used), size(total)).into(),
        remaining: format!("{} available", size(free)).into(),
        percent: label.into(),
        fraction: used as f32 / total as f32,
    }
}

impl Settings {
    pub(super) fn storage_summary(&self) -> String {
        let Some(snapshot) = self.resources else {
            return "Apps, files and RAM".into();
        };
        let disk = usage(snapshot.storage);
        if disk.percent.is_empty() {
            return disk.amount.to_string();
        }
        format!("{}, {}", disk.percent, disk.remaining)
    }

    pub(crate) fn storage_view(&self) -> SettingsView {
        let snapshot = self.resources.unwrap_or_default();
        SettingsView {
            title: "Storage & memory".into(),
            usage: vec![
                usage(snapshot.storage),
                usage(snapshot.ram),
                usage(snapshot.psram),
            ],
            ..SettingsView::default()
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/apps/storage.rs"]
mod tests;
