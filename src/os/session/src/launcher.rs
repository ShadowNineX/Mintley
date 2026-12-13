use mintley_core::apps::{AppId, Report, UserAppId};

use mintley_ui::{AppCard, AppCardKind, AppTile};

const COLUMNS: usize = 3;
const APPS_PER_PAGE: usize = 2 * COLUMNS;

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Action {
    Open(AppId),
    Apps,
}

#[derive(Default)]
pub struct Launcher {
    apps: Vec<UserAppId>,
    catalog: Option<(usize, Vec<UserAppId>)>,
    busy: bool,
    home_focus: usize,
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
            Report::Received(_) | Report::Closed => return false,
            Report::Canceled => self.finish("Installation canceled".into()),
            Report::Installed => self.finish("App installed".into()),
            Report::Removed => self.finish("App removed".into()),
            Report::Running => self.set_busy("Running app…"),
            Report::Result(0) => self.finish(String::new()),
            Report::Result(value) => self.finish(format!("App finished with result {value}")),
            Report::Fault(reason) | Report::Rejected(reason) => {
                self.finish(reason.message().into());
            }
        }
        true
    }

    fn set_apps(&mut self, apps: Vec<UserAppId>) {
        let selected = self.app_at(self.app_focus);
        self.apps = apps;
        if let Some(AppId::User(id)) = selected {
            let system_count = AppId::SYSTEM.len();
            self.app_focus = self.apps.iter().position(|&app| app == id).map_or_else(
                || self.app_focus.min(self.app_count() - 1),
                |index| system_count + index,
            );
        }
    }

    fn finish(&mut self, status: String) {
        self.busy = false;
        self.status = status;
    }

    pub fn set_busy(&mut self, message: &str) {
        self.busy = true;
        self.status = message.into();
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    pub fn move_home_focus(&mut self, direction: i32) {
        self.home_focus = (self.home_focus as i32 + direction)
            .rem_euclid((AppId::SYSTEM.len() + 1) as i32) as usize;
    }

    pub fn home_edge(&mut self, direction: i32) {
        self.home_focus = if direction < 0 {
            0
        } else {
            AppId::SYSTEM.len()
        };
    }

    pub fn home_focus(&self) -> i32 {
        self.home_focus as i32
    }

    pub fn home_action(&self) -> Action {
        AppId::SYSTEM
            .get(self.home_focus)
            .copied()
            .map_or(Action::Apps, Action::Open)
    }

    pub fn home_entries(&self) -> Vec<AppCard> {
        AppId::SYSTEM
            .into_iter()
            .map(|app| {
                let kind = match app {
                    AppId::FocusTimer => AppCardKind::Timer,
                    AppId::Settings => AppCardKind::Settings,
                    AppId::Trmnl => AppCardKind::Trmnl,
                    AppId::User(_) => unreachable!("only system apps have Home shortcuts"),
                };
                (app.title().to_owned(), kind)
            })
            .chain([("Apps".to_owned(), AppCardKind::Apps)])
            .enumerate()
            .map(|(index, (label, kind))| AppCard {
                label: label.into(),
                kind,
                action: index as i32,
            })
            .collect()
    }

    pub fn app_count(&self) -> usize {
        AppId::SYSTEM.len() + self.apps.len()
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
        !self.busy || self.focused_app().is_system()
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
                    label: app_label(app).into(),
                    system: app.is_system(),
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
mod tests {
    use super::*;

    #[test]
    fn pages_through_a_catalog_and_keeps_the_selected_app_after_changes() {
        let mut launcher = Launcher::default();
        launcher.update(Report::CatalogStart(15));
        for index in 0..15 {
            launcher.update(Report::CatalogEntry(
                UserAppId::parse(&format!("app-{index:02}")).unwrap(),
            ));
        }
        launcher.update(Report::CatalogEnd);
        assert_eq!(launcher.page(), (0, 3));
        assert_eq!(launcher.app_entries().len(), 6);
        launcher.move_page(1);
        let selected = launcher.focused_app();
        assert_eq!(launcher.page(), (1, 3));
        launcher.update(Report::CatalogStart(2));
        launcher.update(Report::CatalogEntry(
            UserAppId::parse(selected.id()).unwrap(),
        ));
        launcher.update(Report::CatalogEntry(
            UserAppId::parse("another-app").unwrap(),
        ));
        assert_eq!(launcher.page(), (1, 3));
        launcher.update(Report::CatalogEnd);
        assert_eq!(launcher.focused_app(), selected);
        assert_eq!(launcher.page(), (0, 1));
    }
}
