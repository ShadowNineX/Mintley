use super::{
    AppHost, AppId, Failure, GuestLaunch, GuestReport, UserAppId,
    access::{self, GrantStore},
    wasm,
};
use super::{io::Operation, now_ms};
use crate::os::services::sensor::Link;
use crate::reports::{self, Event};
use mintley::{
    api::{
        Permission,
        request::{Request, Response, Status},
    },
    os::{
        access::Subject,
        app_ui::Page,
        permissions::{Access, Choice, Grants, Prompt, Scope},
    },
};
use std::sync::mpsc::TryRecvError;

struct GuestPresentation {
    launch: Option<GuestLaunch>,
    page: Option<Box<Page>>,
}

impl GuestPresentation {
    fn show(&mut self, page: Page, remember: bool) {
        if remember {
            self.page = Some(Box::new(page.clone()));
        }
        reports::page(self.launch, page);
    }

    fn reopen(&mut self, launch: Option<GuestLaunch>) {
        if self.launch == launch {
            return;
        }
        self.launch = launch;
        if let Some(launch) = launch
            && let Some(page) = self.page.as_deref()
        {
            reports::page(Some(launch), page.clone());
        }
    }
}

struct Pending {
    id: UserAppId,
    presentation: GuestPresentation,
    subject: Subject,
    handle: wasm::Handle,
    request: Request,
    token: Option<u64>,
    deadline: u64,
    turns: u16,
    worker: Option<Operation>,
    waiting_for_network: bool,
    terminal: Option<i32>,
}

struct Inspection {
    token: u64,
    app: AppId,
    subject: Subject,
    reviewed: Grants,
}

#[derive(Clone, Copy)]
struct ActiveGuest {
    id: UserAppId,
    launch: Option<GuestLaunch>,
    subject: Subject,
}

#[derive(Default)]
pub(super) struct Interaction {
    sequence: u64,
    active: Option<ActiveGuest>,
    covered: bool,
    waiting: Vec<Pending>,
    settings: Option<Inspection>,
    deferred: Option<(Prompt, Subject)>,
}

impl Interaction {
    fn token(&mut self) -> u64 {
        self.sequence = (self.sequence.wrapping_add(1) & (u64::MAX >> 1)).max(1);
        self.sequence
    }
    pub(super) fn visible(&self) -> Option<UserAppId> {
        self.active.filter(|_| !self.covered).map(|guest| guest.id)
    }

    fn suspend_requests(&mut self) {
        if let Some((prompt, _)) = self.deferred.take() {
            reports::publish(Event::DismissPermission(prompt.token));
        }
        for pending in &mut self.waiting {
            pending.waiting_for_network = false;
            if let Some(token) = pending.token.take() {
                reports::publish(Event::DismissPermission(token));
            }
            if let Some(worker) = &pending.worker {
                worker.cancel();
            }
        }
    }
    fn remove(&mut self, id: UserAppId) -> Option<Pending> {
        let index = self.waiting.iter().position(|p| p.id == id)?;
        Some(self.waiting.swap_remove(index))
    }
}

impl AppHost {
    #[cfg(feature = "trmnl-x")]
    pub(crate) fn active_launch(&self) -> Option<GuestLaunch> {
        self.interaction.active.and_then(|guest| guest.launch)
    }

    /// Only a launched guest can become visible. An overlay suspends its
    /// pending turn without starting the app again when the overlay closes.
    pub(crate) fn set_guest_foreground(&mut self, visible: Option<UserAppId>) {
        let owner = self
            .interaction
            .active
            .map(|guest| guest.id)
            .filter(|id| Some(*id) == visible);
        if self.interaction.visible() == owner {
            return;
        }
        self.jobs.owner_changed(owner);
        self.interaction.covered = owner.is_none();
        if owner.is_none() {
            self.interaction.suspend_requests();
        }
    }

    pub(super) fn close_guest(&mut self) {
        self.set_guest_foreground(None);
        self.interaction.active = None;
        self.foreground = None;
    }

    fn subject(&self, app: AppId) -> Option<Subject> {
        match app {
            AppId::User(id) => Some(self.store.as_ref()?.load_installed(id).ok()??.subject()),
            AppId::Trmnl => Some(access::TRMNL),
            _ => None,
        }
    }

    pub(super) fn invalidate(&mut self, id: UserAppId) {
        if let Some(old) = self.interaction.remove(id) {
            if let Some(token) = old.token {
                reports::publish(Event::DismissPermission(token));
            }
            wasm::cancel(old.handle);
        }
        let active = self.interaction.active.filter(|guest| guest.id == id);
        if active.is_some() {
            self.close_guest();
        }
        self.jobs.revoke(id);
        self.interaction.settings = None;
        if let Some(launch) = active.and_then(|guest| guest.launch) {
            reports::guest(Some(launch), GuestReport::Closed);
        }
    }

    pub(crate) fn packages_changed(&mut self) {
        if let Some(store) = &self.store {
            self.jobs.packages_changed(store);
        }
        if let Some(active) = self.interaction.active
            && self.subject(AppId::User(active.id)) != Some(active.subject)
        {
            self.invalidate(active.id);
        }
        for index in (0..self.interaction.waiting.len()).rev() {
            let item = &self.interaction.waiting[index];
            if self.subject(AppId::User(item.id)) != Some(item.subject) {
                self.invalidate(item.id);
            }
        }
        self.interaction.settings = None;
    }

    pub(super) fn launch(&mut self, id: UserAppId, launch: Option<GuestLaunch>, reopening: bool) {
        self.foreground = None;
        self.interaction.suspend_requests();
        let Some(app) = self
            .store
            .as_ref()
            .and_then(|store| store.load_installed(id).ok())
            .flatten()
        else {
            if reopening {
                self.close_guest();
                self.invalidate(id);
                return reports::guest(launch, GuestReport::Rejected(Failure::Unavailable));
            }
            self.invalidate(id);
            return;
        };
        let subject = app.subject();
        // The minute tick can reach the store before the package-change flag is polled.
        if !reopening
            && !self.interaction.active.is_some_and(|guest| {
                guest.id == id && guest.launch == launch && guest.subject == subject
            })
        {
            self.invalidate(id);
            return;
        }
        self.interaction.active = Some(ActiveGuest {
            id,
            launch,
            subject,
        });
        self.interaction.covered = false;
        self.jobs.owner_changed(Some(id));
        if let Some(mut old) = self.interaction.remove(id) {
            if old.subject == subject && old.deadline > now_ms() {
                if reopening {
                    // Report the current page before polling can renew consent or emit a result.
                    old.presentation.reopen(launch);
                }
                self.interaction.waiting.push(old);
                return;
            }
            wasm::cancel(old.handle);
        }
        match wasm::start(&app.image, true) {
            Ok((handle, turn)) => self.accept(
                id,
                GuestPresentation { launch, page: None },
                subject,
                handle,
                turn,
                0,
            ),
            Err(error) => reports::guest(launch, GuestReport::Fault(error)),
        }
    }

    fn accept(
        &mut self,
        id: UserAppId,
        mut presentation: GuestPresentation,
        subject: Subject,
        handle: wasm::Handle,
        turn: wasm::Turn,
        turns: u16,
    ) {
        let launch = presentation.launch;
        let (request, terminal) = match turn {
            wasm::Turn::Complete(out) => {
                if let Some(page) = out.page {
                    presentation.show(page, out.toast.is_some());
                    if out.reads_time && out.value == 0 {
                        self.foreground = Some((id, launch));
                    }
                }
                let Some(toast) = out.toast else {
                    return reports::guest(launch, GuestReport::Result(out.value));
                };
                let Some(request) =
                    Request::new(1, Permission::Notifications, toast.text().as_bytes())
                else {
                    return reports::guest(launch, GuestReport::Rejected(Failure::Invalid));
                };
                (request, Some(out.value))
            }
            wasm::Turn::Pending {
                request,
                page,
                toast,
                ..
            } => {
                if toast.is_some() {
                    wasm::cancel(handle);
                    return reports::guest(launch, GuestReport::Fault(Failure::Invalid));
                }
                if let Some(page) = page {
                    presentation.show(page, true);
                }
                (request, None)
            }
        };
        if turns >= 64 || self.interaction.waiting.len() >= 2 {
            wasm::cancel(handle);
            let failure = if turns >= 64 {
                Failure::Budget
            } else {
                Failure::Capacity
            };
            return reports::guest(launch, GuestReport::Fault(failure));
        }
        self.interaction.waiting.push(Pending {
            id,
            presentation,
            subject,
            handle,
            request,
            token: None,
            deadline: now_ms() + 120_000,
            turns: turns + 1,
            worker: None,
            waiting_for_network: false,
            terminal,
        });
    }

    fn finish(&mut self, item: Pending, result: Result<Vec<u8>, Status>) {
        let launch = item.presentation.launch;
        if let Some(value) = item.terminal {
            return reports::guest(launch, GuestReport::Result(value));
        }
        let (status, bytes) = match result {
            Ok(bytes) => (Status::Success, bytes),
            Err(status) => (status, Vec::new()),
        };
        let Some(response) = Response::new(item.request.id, status, &bytes) else {
            wasm::cancel(item.handle);
            return reports::guest(launch, GuestReport::Rejected(Failure::Invalid));
        };
        match wasm::resume(item.handle, response) {
            Ok(turn) => self.accept(
                item.id,
                item.presentation,
                item.subject,
                item.handle,
                turn,
                item.turns,
            ),
            Err(error) => {
                wasm::cancel(item.handle);
                reports::guest(launch, GuestReport::Fault(error));
            }
        }
    }

    pub(crate) fn poll(&mut self, asleep: bool, network_ready: bool, sensor: &mut impl Link) {
        let now = now_ms();
        if asleep {
            self.set_guest_foreground(None);
        }
        let visible = self.interaction.visible();
        if let Some(store) = &self.store {
            self.jobs
                .poll(store, now, asleep, network_ready, visible, sensor);
        }
        let active = self.interaction.active.map(|guest| guest.id);
        self.interaction.waiting.retain(|item| {
            // A covered owner receives its timeout when it becomes visible again.
            if item.deadline <= now && Some(item.id) != active {
                wasm::cancel(item.handle);
                false
            } else {
                true
            }
        });
        let Some(id) = visible else { return };
        if let Some((prompt, subject)) = self.interaction.deferred {
            if self.jobs.deferred(id) == Some((subject, prompt.permission, prompt.scope)) {
                return;
            }
            self.interaction.deferred = None;
            reports::publish(Event::DismissPermission(prompt.token));
        }
        let Some(mut item) = self.interaction.remove(id) else {
            if let Some((subject, permission, scope)) = self.jobs.deferred(id)
                && self.subject(AppId::User(id)) == Some(subject)
            {
                let prompt = Prompt {
                    token: self.interaction.token(),
                    app: AppId::User(id),
                    permission,
                    scope,
                };
                self.interaction.deferred = Some((prompt, subject));
                reports::publish(Event::Permission(prompt));
            }
            return;
        };
        if item.deadline <= now {
            if let Some(token) = item.token {
                reports::publish(Event::DismissPermission(token));
            }
            return self.finish(item, Err(Status::Cancelled));
        }
        if item.token.is_some() {
            self.interaction.waiting.push(item);
            return;
        }
        if item.waiting_for_network && !network_ready {
            self.interaction.waiting.push(item);
            return;
        }
        item.waiting_for_network = false;
        if let Some(worker) = &item.worker {
            if worker.cancelled() {
                return self.finish(item, Err(Status::Cancelled));
            }
            let result = match worker.response.try_recv() {
                Err(TryRecvError::Empty) => {
                    self.interaction.waiting.push(item);
                    return;
                }
                Err(TryRecvError::Disconnected) => Err(Status::Failed),
                Ok(result) => result,
            };
            if self.subject(AppId::User(id)) != Some(item.subject) {
                wasm::cancel(item.handle);
                return reports::guest(
                    item.presentation.launch,
                    GuestReport::Rejected(Failure::Unavailable),
                );
            }
            let valid = GrantStore::open()
                .and_then(|s| s.load(item.subject))
                .is_ok_and(|g| {
                    access::scope(&item.request).is_ok_and(|scope| {
                        g.access(item.request.operation, scope, true) == Access::Allowed
                    })
                });
            return self.finish(item, if valid { result } else { Err(Status::Denied) });
        }
        if item.request.operation == Permission::Bluetooth && sensor.busy() {
            self.interaction.waiting.push(item);
            return;
        }
        let Ok(scope) = access::scope(&item.request) else {
            return self.finish(item, Err(Status::Invalid));
        };
        let Ok(grants) = GrantStore::open().and_then(|store| store.load(item.subject)) else {
            return self.finish(item, Err(Status::Failed));
        };
        let permission = item.request.operation;
        match grants.access(permission, scope, true) {
            Access::Ask => {
                let token = self.interaction.token();
                let prompt = Prompt {
                    token,
                    app: AppId::User(id),
                    permission,
                    scope,
                };
                item.token = Some(token);
                self.interaction.waiting.push(item);
                reports::publish(Event::Permission(prompt));
            }
            Access::Denied | Access::Deferred => self.finish(item, Err(Status::Denied)),
            Access::Allowed => {
                if !network_ready
                    && matches!(permission, Permission::Internet | Permission::LocalNetwork)
                {
                    item.waiting_for_network = true;
                    self.interaction.waiting.push(item);
                    return;
                }
                let subject = item.subject;
                if let Scope::Peer(peer) = scope {
                    if self.subject(AppId::User(id)) != Some(subject) {
                        wasm::cancel(item.handle);
                        return reports::guest(
                            item.presentation.launch,
                            GuestReport::Rejected(Failure::Unavailable),
                        );
                    }
                    if sensor.restoring(peer) {
                        self.interaction.waiting.push(item);
                        return;
                    }
                }
                let result = match permission {
                    Permission::Internet
                    | Permission::LocalNetwork
                    | Permission::Bluetooth
                    | Permission::SharedStorage => match Operation::start(
                        &mut self.workers,
                        id,
                        subject,
                        &item.request,
                        true,
                        item.deadline,
                    ) {
                        Ok(worker) => {
                            item.worker = Some(worker);
                            self.interaction.waiting.push(item);
                            return;
                        }
                        Err(status) => Err(status),
                    },
                    // Shell package edits can land between a guest turn and
                    // this dispatch. Keep short synchronous effects inside
                    // the installation check, just as for permission edits.
                    _ => {
                        let Some(store) = &self.store else {
                            wasm::cancel(item.handle);
                            return reports::guest(
                                item.presentation.launch,
                                GuestReport::Rejected(Failure::Unavailable),
                            );
                        };
                        let outcome = store.with_subject(id, subject, || {
                            Ok(match permission {
                                Permission::BackgroundExecution | Permission::PreventSleep => {
                                    self.jobs.command(id, subject, &grants, &item.request, now)
                                }
                                _ => access::execute(subject, &item.request, true),
                            })
                        });
                        let Ok(result) = outcome else {
                            wasm::cancel(item.handle);
                            return reports::guest(
                                item.presentation.launch,
                                GuestReport::Rejected(Failure::Unavailable),
                            );
                        };
                        result
                    }
                };
                self.finish(item, result);
            }
        }
    }

    fn edit_grants(
        &mut self,
        app: AppId,
        subject: Subject,
        edit: impl FnOnce(&mut mintley::os::permissions::Grants) -> bool,
    ) -> std::io::Result<()> {
        let commit = || {
            let store = GrantStore::open()?;
            let mut grants = store.load(subject)?;
            if edit(&mut grants) {
                store.save(subject, &grants)?;
            }
            Ok(grants)
        };
        let grants = match app {
            AppId::User(id) => self
                .store
                .as_ref()
                .ok_or(std::io::ErrorKind::NotFound)?
                .with_subject(id, subject, commit),
            AppId::Trmnl if subject == access::TRMNL => commit(),
            _ => Err(std::io::ErrorKind::PermissionDenied.into()),
        }?;
        self.jobs.policy_changed(subject, &grants);
        for item in &mut self.interaction.waiting {
            if item.subject == subject {
                item.waiting_for_network = false;
            }
        }
        if app == AppId::Trmnl {
            crate::os::services::trmnl_access::policy_changed();
        }
        Ok(())
    }

    pub(crate) fn answer(&mut self, token: u64, choice: Choice) {
        if token >> 63 != 0 {
            crate::os::services::trmnl_access::answer(token, choice);
            return;
        }
        let Some(id) = self.interaction.visible() else {
            return;
        };
        if let Some((prompt, subject)) = self.interaction.deferred {
            if prompt.token != token {
                return;
            }
            self.interaction.deferred = None;
            if self.jobs.deferred(id) != Some((subject, prompt.permission, prompt.scope)) {
                return;
            }
            if choice == Choice::Back {
                self.jobs.dismiss(id);
                return;
            }
            let result = self.edit_grants(prompt.app, subject, |g| {
                g.access(prompt.permission, prompt.scope, true) == Access::Ask
                    && g.choose(prompt.permission, prompt.scope, choice)
            });
            if result.is_err() || choice != Choice::Always {
                self.jobs.dismiss(id);
            }
            return;
        }
        let Some(mut item) = self.interaction.remove(id) else {
            return;
        };
        if item.token != Some(token) {
            self.interaction.waiting.push(item);
            return;
        }
        if self.subject(AppId::User(id)) != Some(item.subject) {
            wasm::cancel(item.handle);
            return reports::guest(
                item.presentation.launch,
                GuestReport::Rejected(Failure::Unavailable),
            );
        }
        if choice == Choice::Back || item.deadline <= now_ms() {
            return self.finish(item, Err(Status::Cancelled));
        }
        let Ok(scope) = access::scope(&item.request) else {
            return self.finish(item, Err(Status::Invalid));
        };
        let saved = self.edit_grants(AppId::User(id), item.subject, |grants| {
            let permission = item.request.operation;
            grants.access(permission, scope, true) == Access::Ask
                && grants.choose(permission, scope, choice)
        });
        if saved.is_err() {
            return self.finish(item, Err(Status::Failed));
        }
        item.token = None;
        self.interaction.waiting.push(item);
    }

    pub(crate) fn inspect(&mut self, app: AppId) {
        self.interaction.settings = None;
        let Some(subject) = self.subject(app) else {
            return;
        };
        let Ok(grants) = GrantStore::open().and_then(|s| s.load(subject)) else {
            return;
        };
        let token = self.interaction.token();
        let mut summary = grants.summary(app, token);
        self.interaction.settings = Some(Inspection {
            token,
            app,
            subject,
            reviewed: grants,
        });
        summary.running = matches!(app,AppId::User(id) if self.jobs.running(id));
        reports::access(summary);
    }

    pub(crate) fn change(
        &mut self,
        token: u64,
        permission: Permission,
        selected: Option<Scope>,
        choice: Option<Choice>,
    ) {
        let Some(inspection) = self
            .interaction
            .settings
            .take_if(|view| view.token == token)
        else {
            return;
        };
        let app = inspection.app;
        let mut applied = false;
        let result = self.edit_grants(app, inspection.subject, |grants| {
            applied = *grants == inspection.reviewed
                && selected.is_none_or(|scope| scope.valid_for_app(app, permission))
                && grants.change_setting(permission, selected, choice);
            applied
        });
        if result.is_ok()
            && applied
            && let AppId::User(id) = app
        {
            self.invalidate(id);
        }
        self.inspect(app);
    }

    pub(crate) fn stop_service(&mut self, token: u64) {
        let Some(Inspection {
            token: expected,
            app: AppId::User(id),
            subject,
            ..
        }) = self.interaction.settings
        else {
            return;
        };
        if token != expected {
            return;
        }
        if self.subject(AppId::User(id)) == Some(subject) {
            self.jobs.revoke(id);
        }
        self.inspect(AppId::User(id));
    }

    #[cfg(not(feature = "trmnl-x"))]
    pub(super) fn access_command(&mut self, line: &str) -> bool {
        let fields: Vec<_> = line.split(' ').collect();
        match fields.as_slice() {
            ["sleep-held"] => {
                println!(
                    "MINTLEY SLEEP_HELD {}",
                    u8::from(self.jobs.blocks_sleep(now_ms()))
                );
            }
            ["visible", "-"] => self.set_guest_foreground(None),
            ["visible", id] => {
                if let Some(id) = UserAppId::parse(id) {
                    self.set_guest_foreground(Some(id));
                }
            }
            ["heap"] => {
                use crate::drivers::resources;
                let ram = resources::internal_ram();
                let psram = resources::psram();
                let (low_ram, low_psram) = resources::minimum_free();
                println!(
                    "MINTLEY HEAP {} {} {} {} {} {}",
                    ram.total, ram.free, low_ram, psram.total, psram.free, low_psram
                );
            }
            ["answer", token, choice] => {
                if let (Ok(token), Some(choice)) = (token.parse(), Choice::parse(choice)) {
                    self.answer(token, choice)
                }
            }
            ["stop-service", token] => {
                if let Ok(token) = token.parse() {
                    self.stop_service(token);
                }
            }
            ["inspect", id] => {
                if let Some(app) = AppId::parse(id) {
                    self.inspect(app)
                }
            }
            ["change", token, permission, choice, rest @ ..] => {
                let selected = match rest {
                    [] => None,
                    [scope] => {
                        let Some(scope) = scope.parse().ok().and_then(Scope::decode) else {
                            return true;
                        };
                        Some(scope)
                    }
                    _ => return true,
                };
                if let (Ok(token), Some(permission)) = (
                    token.parse(),
                    permission
                        .parse::<u8>()
                        .ok()
                        .and_then(|p| Permission::try_from(p).ok()),
                ) && (*choice == "ask" || Choice::parse(choice).is_some())
                {
                    self.change(token, permission, selected, Choice::parse(choice));
                }
            }
            _ => return false,
        }
        true
    }

    #[cfg(feature = "trmnl-x")]
    pub(crate) fn sensor_pending(&self) -> bool {
        // A foreground request can cross the idle deadline before it gets
        // a worker, while the radio starts or reconnects after standby.
        self.interaction.waiting.iter().any(|item| {
            Some(item.id) == self.interaction.visible()
                && item.request.operation == Permission::Bluetooth
                && item.token.is_none()
                && item.deadline > now_ms()
        })
    }

    #[cfg(feature = "trmnl-x")]
    pub(crate) fn wake(&self, wall_ms: u64) -> mintley::os::power::ServicePower {
        let now = now_ms();
        let wake = self.jobs.next_wake(now).map(|mut job| {
            job.at_ms = wall_ms.saturating_add(job.at_ms.saturating_sub(now));
            job
        });
        mintley::os::power::ServicePower {
            next: wake,
            held: self.jobs.blocks_sleep(now),
        }
    }
}
