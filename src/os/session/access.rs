//! Settings navigation for reviewing OS-owned permission grants.
use super::{Effect, Layer, Session};
use crate::apps::views::{Control, SettingsView};
use crate::os::{
    apps::AppId,
    navigation::NavigationInput as Input,
    permissions::{Choice, Permission, Prompt, Scope, Summary},
    touch::Zone,
};

#[derive(Clone, Copy, Default)]
enum Page {
    #[default]
    Apps,
    Permissions(AppId),
    Choice(AppId, Permission),
    Resource(AppId, Permission),
}
#[derive(Clone, PartialEq, Eq)]
struct Peer {
    id: String,
    name: String,
    address: [u8; 6],
}
#[derive(Default)]
pub(super) struct Access {
    page: Page,
    focus: usize,
    apps_focus: usize,
    permissions_focus: usize,
    awaiting: bool,
    summary: Option<Summary>,
    armed: bool,
    notice: &'static str,
    staged: Option<Scope>,
    peers: Vec<Peer>,
}
impl Access {
    pub fn choosing(&self) -> bool {
        matches!(self.page, Page::Choice(..) | Page::Resource(..))
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}
fn scoped(permission: Permission) -> bool {
    matches!(
        permission,
        Permission::SharedStorage | Permission::Bluetooth | Permission::DeviceInformation
    )
}

fn parse_peer(id: &str) -> Option<[u8; 6]> {
    let bytes = id.as_bytes();
    if bytes.len() != 13
        || !bytes.iter().all(u8::is_ascii_hexdigit)
        || !matches!(bytes[12], b'0'..=b'3')
    {
        return None;
    }
    let mut address = [0; 6];
    for (out, pair) in address.iter_mut().zip(bytes[..12].as_chunks::<2>().0) {
        *out = u8::from_str_radix(core::str::from_utf8(pair).ok()?, 16).ok()?;
    }
    (address != [0; 6]).then_some(address)
}
fn name(permission: Permission) -> &'static str {
    match permission {
        Permission::Internet => "Internet",
        Permission::LocalNetwork => "Local network",
        Permission::Notifications => "Notifications",
        Permission::SharedStorage => "Shared storage",
        Permission::Bluetooth => "Bluetooth",
        Permission::DeviceInformation => "Device information",
        Permission::BackgroundExecution => "Background execution",
        Permission::PreventSleep => "Prevent sleep",
    }
}
fn choice_label(choice: Option<Choice>) -> &'static str {
    match choice {
        None | Some(Choice::Back) => "Ask",
        Some(Choice::Deny) => "Deny",
        Some(Choice::WhileOpen) => "While open",
        Some(Choice::Always) => "Always allow",
    }
}
fn row(action: usize, label: &str, detail: &str) -> Control {
    Control {
        label: label.into(),
        detail: detail.into(),
        enabled: true,
        action: action as i32,
        ..Control::default()
    }
}
impl Session {
    fn access_peers(&self) -> Vec<Peer> {
        let mut peers: Vec<_> = self
            .settings()
            .connectable_ble_peers()
            .filter_map(|item| {
                let address = parse_peer(&item.id)?;
                let name: String = item
                    .name
                    .chars()
                    .filter(|ch| !ch.is_control())
                    .take(48)
                    .collect();
                Some(Peer {
                    id: item.id.to_ascii_lowercase(),
                    name,
                    address,
                })
            })
            .collect();
        peers.sort_unstable_by(|a, b| a.id.cmp(&b.id).then(a.name.cmp(&b.name)));
        peers.dedup_by(|a, b| a.id == b.id);
        // Scope carries six bytes, so two address types for the same address
        // cannot be distinguished safely by the permission host.
        let ambiguous: Vec<_> = peers
            .iter()
            .filter(|peer| {
                peers
                    .iter()
                    .any(|other| other.address == peer.address && other.id != peer.id)
            })
            .map(|peer| peer.address)
            .collect();
        peers.retain(|peer| !ambiguous.contains(&peer.address));
        peers
    }

    fn access_apps(&self) -> Vec<AppId> {
        std::iter::once(AppId::Trmnl)
            .chain(self.launcher.installed_apps().map(AppId::User))
            .collect()
    }
    pub(super) fn access_catalog_changed(&mut self) {
        if self.layer != Layer::Access {
            return;
        }
        let selected = match self.access.page {
            Page::Apps => None,
            Page::Permissions(app) | Page::Choice(app, _) | Page::Resource(app, _) => Some(app),
        };
        if selected.is_some_and(|app| !self.access_apps().contains(&app)) {
            self.access.reset();
        } else {
            self.access.armed = false;
            self.access.staged = None;
            self.access.peers.clear();
            if let Page::Resource(app, permission) = self.access.page {
                self.access.page = Page::Choice(app, permission);
                self.access.focus = 0;
            }
        }
        self.dirty = true;
    }
    /// Accept only a response for the still-visible selection; the host checks
    /// the opaque token against the exact installation and record revision.
    pub fn access(&mut self, summary: Summary) -> bool {
        let app = match self.access.page {
            Page::Permissions(app) | Page::Choice(app, _) | Page::Resource(app, _) => app,
            Page::Apps => return false,
        };
        if !self.access.awaiting
            || self.layer != Layer::Access
            || summary.app != app
            || summary.token == 0
            || !self.access_apps().contains(&app)
        {
            return false;
        }
        if let Page::Choice(app, permission) | Page::Resource(app, permission) = self.access.page
            && summary.declared & permission.bit() == 0
        {
            self.access.page = Page::Permissions(app);
            self.access.focus = 0;
        }
        if matches!(self.access.page, Page::Permissions(_)) {
            let count = Permission::ALL
                .into_iter()
                .filter(|p| summary.declared & p.bit() != 0)
                .count()
                + usize::from(summary.running);
            self.access.focus = self.access.focus.min(count);
        }
        self.access.summary = Some(summary);
        self.access.staged = None;
        self.access.peers.clear();
        self.access.awaiting = false;
        self.access.armed = false;
        self.access.notice = "";
        self.dirty = true;
        true
    }
    pub(super) fn access_view(&mut self) -> SettingsView {
        let app_list = self.access_apps();
        let (title, label, rows) = match self.access.page {
            Page::Apps => (
                "Apps".to_owned(),
                "Permissions".to_owned(),
                app_list
                    .iter()
                    .map(|app| (app.title().to_owned(), String::new()))
                    .collect::<Vec<_>>(),
            ),
            Page::Permissions(app) => {
                let rows = self.access.summary.map_or_else(Vec::new, |summary| {
                    Permission::ALL
                        .into_iter()
                        .filter(|p| summary.declared & p.bit() != 0)
                        .map(|p| {
                            (
                                name(p).to_owned(),
                                choice_label(summary.decision(p)).to_owned(),
                            )
                        })
                        .chain(summary.running.then(|| {
                            ("Stop service".to_owned(), "Running or scheduled".to_owned())
                        }))
                        .collect()
                });
                (app.title().to_owned(), "Permissions".to_owned(), rows)
            }
            Page::Choice(app, permission) => {
                let mut rows: Vec<_> = [
                    None,
                    Some(Choice::Deny),
                    Some(Choice::WhileOpen),
                    Some(Choice::Always),
                ]
                .into_iter()
                .map(|choice| {
                    let current = self.access.summary.is_some_and(|summary| {
                        summary.decision(permission) == choice
                            && self
                                .access
                                .staged
                                .is_none_or(|scope| scope == summary.scope(permission))
                    });
                    (
                        choice_label(choice).to_owned(),
                        if current {
                            "Current".to_owned()
                        } else {
                            String::new()
                        },
                    )
                })
                .collect();
                if scoped(permission) {
                    rows.push((
                        match permission {
                            Permission::SharedStorage => "Choose folder",
                            Permission::Bluetooth => "Choose device",
                            Permission::DeviceInformation => "Choose reading",
                            _ => unreachable!(),
                        }
                        .to_owned(),
                        String::new(),
                    ));
                }
                (name(permission).to_owned(), app.title().to_owned(), rows)
            }
            Page::Resource(app, permission) => {
                let rows = match permission {
                    Permission::SharedStorage => [Scope::Documents, Scope::Downloads]
                        .into_iter()
                        .map(|scope| (scope.label(), String::new()))
                        .collect(),
                    Permission::DeviceInformation => Scope::device_scopes(app)
                        .iter()
                        .map(|scope| (scope.label(), String::new()))
                        .collect(),
                    Permission::Bluetooth => self
                        .access
                        .peers
                        .iter()
                        .map(|peer| {
                            let address = Scope::Peer(peer.address).label();
                            if peer.name.trim().is_empty() {
                                (address, String::new())
                            } else {
                                (peer.name.clone(), address)
                            }
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                ("Choose resource".to_owned(), app.title().to_owned(), rows)
            }
        };
        let count = rows.len();
        let page_start = self.access.focus.saturating_sub(1) / 6 * 6;
        let entries = rows
            .into_iter()
            .enumerate()
            .skip(page_start)
            .take(6)
            .map(|(i, (label, detail))| row(i + 1, &label, &detail))
            .collect();
        let status = if !self.access.notice.is_empty() {
            self.access.notice.to_owned()
        } else if let Page::Resource(_, Permission::Bluetooth) = self.access.page
            && self.access.peers.is_empty()
        {
            "No connectable devices. Scan in Bluetooth LE Settings.".into()
        } else if let Page::Choice(app, permission) = self.access.page {
            self.access
                .summary
                .map(|summary| {
                    let staged = self.access.staged;
                    let scope = staged.unwrap_or_else(|| summary.scope(permission));
                    if scoped(permission)
                        && staged.is_none()
                        && (summary.decision(permission).is_none()
                            || !scope.valid_for_app(app, permission))
                    {
                        "Choose a resource below or let the app request one.".into()
                    } else if staged.is_some() && scope != Scope::TrmnlCloud {
                        format!("Selected: {}. Choose an access level.", scope.label())
                    } else {
                        Prompt {
                            token: summary.token,
                            app,
                            permission,
                            scope,
                        }
                        .description()
                    }
                })
                .unwrap_or_default()
        } else if matches!(self.access.page, Page::Permissions(_)) && self.access.summary.is_none()
        {
            "Loading permissions…".into()
        } else if count == 0 {
            "No declared permissions".into()
        } else {
            String::new()
        };
        self.access.armed = true;
        SettingsView {
            title,
            label,
            status,
            focus: self.access.focus as i32,
            controls: vec![row(0, "Back", "")],
            entries,
            compact: true,
            ..SettingsView::default()
        }
    }
    pub(super) fn access_input(&mut self, input: Input) -> Effect {
        let apps = self.access_apps();
        let count = match self.access.page {
            Page::Apps => apps.len(),
            Page::Permissions(_) => self.access.summary.map_or(0, |s| {
                Permission::ALL
                    .into_iter()
                    .filter(|p| s.declared & p.bit() != 0)
                    .count()
                    + usize::from(s.running)
            }),
            Page::Choice(_, permission) => 4 + usize::from(scoped(permission)),
            Page::Resource(_, Permission::Bluetooth) => self.access.peers.len(),
            Page::Resource(_, Permission::SharedStorage) => 2,
            Page::Resource(app, Permission::DeviceInformation) => Scope::device_scopes(app).len(),
            Page::Resource(_, _) => 0,
        };
        let direction = match input {
            Input::Touch(Zone::Left) => -1,
            Input::Touch(Zone::Right) => 1,
            Input::Move(d) | Input::Vertical(d) | Input::Group(d) | Input::Page(d) => d.signum(),
            _ => 0,
        };
        if direction != 0 {
            self.access.focus =
                (self.access.focus as i32 + direction).rem_euclid((count + 1) as i32) as usize;
            self.access.armed = false;
            self.dirty = true;
            return Effect::None;
        }
        let back = input == Input::Back
            || input == Input::Connectivity
            || (input.activates() && self.access.focus == 0 && self.access.armed);
        if back {
            self.access.notice = "";
            self.access.armed = false;
            self.dirty = true;
            match self.access.page {
                Page::Apps => {
                    self.layer = Layer::SETTINGS;
                    self.access.reset();
                }
                Page::Permissions(_) => {
                    self.access.page = Page::Apps;
                    self.access.summary = None;
                    self.access.focus = self.access.apps_focus.min(apps.len());
                    self.access.awaiting = false;
                }
                Page::Choice(app, _) => {
                    self.access.staged = None;
                    self.access.peers.clear();
                    self.access.page = Page::Permissions(app);
                    self.access.focus = self.access.permissions_focus.min(
                        self.access
                            .summary
                            .map_or(0, |s| s.declared.count_ones() as usize),
                    );
                }
                Page::Resource(app, permission) => {
                    self.access.staged = None;
                    self.access.peers.clear();
                    self.access.page = Page::Choice(app, permission);
                    self.access.focus = 5;
                }
            }
            return Effect::None;
        }
        if !input.activates() || !self.access.armed || self.access.focus == 0 {
            return Effect::None;
        }
        match self.access.page {
            Page::Apps => {
                let Some(&app) = apps.get(self.access.focus - 1) else {
                    return Effect::None;
                };
                self.access.apps_focus = self.access.focus;
                self.access.page = Page::Permissions(app);
                self.access.awaiting = true;
                self.access.summary = None;
                self.access.focus = 0;
                self.access.armed = false;
                self.dirty = true;
                Effect::InspectAccess(app)
            }
            Page::Permissions(app) => {
                let Some(summary) = self.access.summary else {
                    return Effect::None;
                };
                let permissions = Permission::ALL
                    .into_iter()
                    .filter(|p| summary.declared & p.bit() != 0)
                    .count();
                if summary.running && self.access.focus == permissions + 1 {
                    self.access.summary = None;
                    self.access.awaiting = true;
                    self.access.armed = false;
                    self.access.notice = "Stopping…";
                    self.dirty = true;
                    return Effect::StopService(summary.token);
                }
                let Some(permission) = Permission::ALL
                    .into_iter()
                    .filter(|p| summary.declared & p.bit() != 0)
                    .nth(self.access.focus - 1)
                else {
                    return Effect::None;
                };
                self.access.permissions_focus = self.access.focus;
                self.access.page = Page::Choice(app, permission);
                self.access.staged = None;
                self.access.peers.clear();
                self.access.focus = 0;
                self.access.armed = false;
                self.dirty = true;
                Effect::None
            }
            Page::Choice(app, permission) => {
                if !apps.contains(&app) {
                    return Effect::None;
                }
                let Some(summary) = self.access.summary else {
                    return Effect::None;
                };
                if summary.declared & permission.bit() == 0 {
                    return Effect::None;
                }
                if self.access.focus == 5 && scoped(permission) {
                    self.access.peers = if permission == Permission::Bluetooth {
                        self.access_peers()
                    } else {
                        Vec::new()
                    };
                    self.access.page = Page::Resource(app, permission);
                    self.access.focus = 0;
                    self.access.staged = None;
                    self.access.notice = "";
                    self.access.armed = false;
                    self.dirty = true;
                    return Effect::None;
                }
                let choice = match self.access.focus {
                    1 => None,
                    2 => Some(Choice::Deny),
                    3 => Some(Choice::WhileOpen),
                    4 => Some(Choice::Always),
                    _ => return Effect::None,
                };
                if choice.is_some()
                    && scoped(permission)
                    && self.access.staged.is_none()
                    && (summary.decision(permission).is_none()
                        || !summary
                            .scope(permission)
                            .valid_for_app(summary.app, permission))
                {
                    self.access.notice = "Choose a resource below or let the app request one.";
                    self.access.armed = false;
                    self.dirty = true;
                    return Effect::None;
                }
                if choice.is_some()
                    && permission == Permission::Bluetooth
                    && self.access.staged.is_some()
                    && self.access_peers() != self.access.peers
                {
                    self.access.staged = None;
                    self.access.peers.clear();
                    self.access.notice = "Device list changed. Choose again.";
                    self.access.armed = false;
                    self.dirty = true;
                    return Effect::None;
                }
                let staged = self.access.staged.take();
                self.access.peers.clear();
                self.access.summary = None;
                self.access.awaiting = true;
                self.access.armed = false;
                self.access.notice = "Saving…";
                self.dirty = true;
                match (staged, choice) {
                    (Some(scope), Some(choice)) => {
                        Effect::ChangeScopedAccess(summary.token, permission, scope, choice)
                    }
                    (_, choice) => Effect::ChangeAccess(summary.token, permission, choice),
                }
            }
            Page::Resource(app, permission) => {
                if !apps.contains(&app)
                    || self.access.summary.is_none_or(|summary| {
                        summary.app != app || summary.declared & permission.bit() == 0
                    })
                {
                    return Effect::None;
                }
                if permission == Permission::Bluetooth && self.access_peers() != self.access.peers {
                    self.access.peers = self.access_peers();
                    self.access.focus = 0;
                    self.access.notice = "Device list changed. Select again.";
                    self.access.armed = false;
                    self.dirty = true;
                    return Effect::None;
                }
                let scope = match (permission, self.access.focus) {
                    (Permission::SharedStorage, 1) => Some(Scope::Documents),
                    (Permission::SharedStorage, 2) => Some(Scope::Downloads),
                    (Permission::DeviceInformation, index) => {
                        Scope::device_scopes(app).get(index - 1).copied()
                    }
                    (Permission::Bluetooth, index) => self
                        .access
                        .peers
                        .get(index - 1)
                        .map(|peer| Scope::Peer(peer.address)),
                    _ => None,
                };
                let Some(scope) = scope else {
                    return Effect::None;
                };
                self.access.staged = Some(scope);
                self.access.page = Page::Choice(app, permission);
                self.access.focus = 0;
                self.access.notice = "";
                self.access.armed = false;
                self.dirty = true;
                Effect::None
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/os/access_picker.rs"]
mod tests;
