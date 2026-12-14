use crate::os::apps::{AppId, GuestReport, Report, UserAppId};

use crate::ui::AppTile;

const COLUMNS: usize = 3;
const APPS_PER_PAGE: usize = 2 * COLUMNS;

#[derive(Default)]
pub struct Launcher {
    apps: Vec<UserAppId>,
    builtins: Vec<(UserAppId, String)>,
    catalog: Option<(usize, Vec<UserAppId>)>,
    busy: bool,
    guest_busy: bool,
    app_focus: usize,
    status: String,
}

impl Launcher {
    pub fn update(&mut self, report: Report) -> bool {
        match report {
            Report::CatalogStart(count) => {
                self.catalog = Some((count, Vec::new()));
                return false;
            }
            Report::CatalogEntry(id) => {
                if let Some((count, apps)) = &mut self.catalog
                    && apps.len() < *count
                {
                    apps.push(id);
                }
                return false;
            }
            Report::CatalogEnd => {
                let Some((count, mut apps)) = self.catalog.take() else {
                    return false;
                };
                apps.sort_unstable();
                apps.dedup();
                if apps.len() != count {
                    return false;
                }
                self.set_apps(apps);
            }
            Report::Received(0) => self.set_busy("Installing app…"),
            Report::Received(_)
            | Report::Closed
            | Report::Running
            | Report::Result(_)
            | Report::Fault(_) => return false,
            Report::Canceled => self.finish("Installation canceled".into()),
            Report::Installed => self.finish("App installed".into()),
            Report::Removed => self.finish("App removed".into()),
            Report::Rejected(reason) => self.finish(reason.message().into()),
        }
        true
    }

    fn set_apps(&mut self, apps: Vec<UserAppId>) {
        let selected = self.app_at(self.app_focus);
        self.apps = apps;
        self.apps.extend(self.builtins.iter().map(|(id, _)| *id));
        self.apps.sort_unstable();
        self.apps.dedup();
        if let Some(AppId::User(id)) = selected {
            let system_count = AppId::SYSTEM.len();
            self.app_focus = self.apps.iter().position(|&app| app == id).map_or_else(
                || self.app_focus.min(self.app_count() - 1),
                |index| system_count + index,
            );
        }
    }

    pub fn register_builtin(&mut self, id: UserAppId, title: String) -> bool {
        if self.contains(id) || title.trim().is_empty() {
            return false;
        }
        self.builtins.push((id, title));
        self.apps.push(id);
        self.apps.sort_unstable();
        true
    }
    pub fn is_builtin(&self, id: UserAppId) -> bool {
        self.builtins.iter().any(|(item, _)| *item == id)
    }
    fn builtin_title(&self, id: UserAppId) -> Option<&str> {
        self.builtins
            .iter()
            .find(|(item, _)| *item == id)
            .map(|(_, title)| title.as_str())
    }
    fn finish(&mut self, status: String) {
        self.busy = false;
        self.status = status;
    }

    pub fn guest(&mut self, report: GuestReport) {
        match report {
            GuestReport::Running => {
                self.guest_busy = true;
                if !self.busy {
                    self.status.clear();
                }
            }
            GuestReport::Result(0) => self.finish_guest(String::new()),
            GuestReport::Result(value) => {
                self.finish_guest(format!("App finished with result {value}"))
            }
            GuestReport::Fault(reason) | GuestReport::Rejected(reason) => {
                self.finish_guest(reason.message().into());
            }
            GuestReport::Closed => self.cancel_guest(),
        }
    }

    fn finish_guest(&mut self, status: String) {
        self.cancel_guest();
        if !self.busy {
            self.status = status;
        }
    }

    pub fn cancel_guest(&mut self) {
        self.guest_busy = false;
    }

    pub fn startup_failed(&mut self) {
        self.finish_guest("Startup app unavailable".into());
    }
    pub fn set_busy(&mut self, message: &str) {
        self.busy = true;
        self.status = message.into();
    }

    pub fn status(&self) -> &str {
        if self.guest_busy && !self.busy {
            "Running app…"
        } else {
            &self.status
        }
    }

    pub fn app_count(&self) -> usize {
        AppId::SYSTEM.len() + self.apps.len()
    }

    pub fn startup_apps(&self) -> impl Iterator<Item = AppId> + '_ {
        AppId::SYSTEM
            .into_iter()
            .chain(self.apps.iter().copied().map(AppId::User))
    }
    pub fn startup_label(&self, app: AppId) -> String {
        match app {
            AppId::User(id) => self
                .builtin_title(id)
                .map(str::to_owned)
                .unwrap_or_else(|| app_label(app)),
            _ => app.title().to_owned(),
        }
    }
    pub fn installed_apps(&self) -> impl Iterator<Item = UserAppId> + '_ {
        self.apps.iter().copied().filter(|id| !self.is_builtin(*id))
    }
    pub fn contains(&self, id: UserAppId) -> bool {
        self.apps.binary_search(&id).is_ok()
    }

    fn app_at(&self, index: usize) -> Option<AppId> {
        AppId::SYSTEM.get(index).copied().or_else(|| {
            self.apps
                .get(index - AppId::SYSTEM.len())
                .copied()
                .map(AppId::User)
        })
    }

    pub fn move_app_focus(&mut self, direction: i32) {
        self.app_focus =
            (self.app_focus as i32 + direction).rem_euclid(self.app_count() as i32) as usize;
    }

    pub fn move_row(&mut self, direction: i32) {
        let rows = self.app_count().div_ceil(COLUMNS);
        let row = self.app_focus / COLUMNS;
        let next = (row as i32 + direction.signum()).rem_euclid(rows as i32) as usize;
        let column = self.app_focus % COLUMNS;
        self.app_focus = (next * COLUMNS + column).min(self.app_count() - 1);
    }

    pub fn move_page(&mut self, direction: i32) {
        let (page, pages) = self.page();
        if pages == 1 {
            return;
        }
        let next = (page as i32 + direction.signum()).rem_euclid(pages as i32) as usize;
        let offset = self.app_focus % APPS_PER_PAGE;
        self.app_focus = (next * APPS_PER_PAGE + offset).min(self.app_count() - 1);
    }

    pub fn app_focus(&self) -> i32 {
        self.app_focus as i32
    }

    pub fn focused_app(&self) -> AppId {
        self.app_at(self.app_focus).unwrap()
    }

    pub fn can_open(&self) -> bool {
        !(self.busy || self.guest_busy)
            || self.focused_app().is_system()
            || matches!(self.focused_app(), AppId::User(id) if self.is_builtin(id))
    }

    pub fn page(&self) -> (usize, usize) {
        (
            self.app_focus / APPS_PER_PAGE,
            self.app_count().div_ceil(APPS_PER_PAGE),
        )
    }

    pub fn app_entries(&self) -> Vec<AppTile> {
        let (page, _) = self.page();
        let start = page * APPS_PER_PAGE;
        (start..(start + APPS_PER_PAGE).min(self.app_count()))
            .filter_map(|index| {
                let app = self.app_at(index)?;
                Some(AppTile {
                    label: match app {
                        AppId::User(id) => self
                            .builtin_title(id)
                            .map(str::to_owned)
                            .unwrap_or_else(|| app_label(app)),
                        _ => app_label(app),
                    }
                    .into(),
                    system: app.is_system()
                        || matches!(app, AppId::User(id) if self.is_builtin(id)),
                    action: index as i32,
                })
            })
            .collect()
    }
}

pub fn app_label(app: AppId) -> String {
    let mut label = app.title().replace('-', " ");
    if let Some(initial) = label.get_mut(..1) {
        initial.make_ascii_uppercase();
    }
    label
}

#[cfg(test)]
#[path = "../../../tests/os/session/launcher.rs"]
mod tests;
