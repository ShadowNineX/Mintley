//! Bounded background-service execution. The supervisor owns scheduling; this
//! adapter owns per-run Wasm instances and bounded service workers.
use super::io::{Operation, Pool};
use super::{
    access::{self, GrantStore},
    store::AppStore,
    wasm::{self, Handle, Turn},
};
use crate::os::services::sensor::Link;
use mintley::{
    api::{
        Permission,
        request::{Request, Response, Status},
    },
    os::{
        access::Subject,
        apps::UserAppId,
        permissions::{Access, Grants, Scope},
        supervisor::{Action, Error, Key, ServiceKind, Supervisor, Work},
    },
};
use std::sync::mpsc::TryRecvError;

const MAX_JOBS: usize = 8;

struct Pending {
    handle: Handle,
    request: Request,
    worker: Option<Operation>,
    deferred: Option<Scope>,
    dismissed: bool,
    waiting_for_network: bool,
}
struct Job {
    id: UserAppId,
    subject: Subject,
    key: Key,
    registration: [u8; 21],
    pending: Option<Pending>,
    token: Option<u64>,
    remove: bool,
    required: u16,
    eligible: bool,
    timeout_ms: u64,
    deadline_ms: u64,
}

pub(super) struct Jobs {
    workers: Pool,
    supervisor: Supervisor<MAX_JOBS>,
    jobs: Vec<Job>,
    paused: bool,
    owner: Option<UserAppId>,
}
impl Jobs {
    pub(super) fn io_idle(&self) -> bool {
        self.workers.is_idle()
    }

    pub(super) fn new() -> Self {
        Self {
            workers: Pool::new("mintley-service", 12 * 1024),
            supervisor: Supervisor::new(),
            jobs: Vec::new(),
            paused: false,
            owner: None,
        }
    }

    /// Register/stop a declared service, or renew/release its wake hold.
    pub(super) fn command(
        &mut self,
        id: UserAppId,
        subject: Subject,
        grants: &Grants,
        request: &Request,
        now_ms: u64,
    ) -> Result<Vec<u8>, Status> {
        if grants.identity != subject.identity || grants.policy(false).declared != subject.declared
        {
            return Err(Status::Denied);
        }
        let bytes = request.payload();
        match request.operation {
            Permission::BackgroundExecution if bytes.len() == 5 && bytes[0] == 1 => {
                let key = Key {
                    app: subject.identity,
                    service: u32::from_le_bytes(bytes[1..5].try_into().unwrap()),
                };
                let Some(job) = self
                    .jobs
                    .iter_mut()
                    .find(|job| job.id == id && job.subject == subject && job.key == key)
                else {
                    return Err(Status::Invalid);
                };
                job.remove = true;
                cancel_pending(job);
                self.supervisor.stop(key);
                if self.supervisor.remove(key) {
                    self.jobs.retain(|job| job.key != key);
                }
                Ok(Vec::new())
            }
            Permission::BackgroundExecution if bytes.len() == 21 && bytes[0] == 0 => {
                let service = u32::from_le_bytes(bytes[1..5].try_into().unwrap());
                if service >= 16 || subject.services & (1u16 << service) == 0 {
                    return Err(Status::Denied);
                }
                let kind = match bytes[5] {
                    0 => ServiceKind::Short,
                    1 => ServiceKind::Ongoing,
                    2 => ServiceKind::Scheduled,
                    _ => return Err(Status::Invalid),
                };
                let delay = u32::from_le_bytes(bytes[6..10].try_into().unwrap());
                let interval = u32::from_le_bytes(bytes[10..14].try_into().unwrap());
                let timeout = u32::from_le_bytes(bytes[14..18].try_into().unwrap());
                let required = u16::from_le_bytes(bytes[18..20].try_into().unwrap());
                let network = match bytes[20] {
                    0 => false,
                    1 => true,
                    _ => return Err(Status::Invalid),
                };
                if required & !subject.declared != 0
                    || (kind != ServiceKind::Scheduled && interval != 0)
                    || (required & (Permission::Internet.bit() | Permission::LocalNetwork.bit())
                        != 0
                        && !network)
                {
                    return Err(Status::Invalid);
                }
                let key = Key {
                    app: subject.identity,
                    service,
                };
                // Reopening an app may repeat its startup request. Preserve the
                // original deadline and worker when the declaration is identical.
                if let Some(job) = self.jobs.iter().find(|job| job.key == key) {
                    if !job.remove && job.subject == subject && job.registration == bytes {
                        return Ok(Vec::new());
                    }
                    return Err(Status::Capacity);
                }
                if self.jobs.len() >= MAX_JOBS {
                    return Err(Status::Capacity);
                }
                let work = Work {
                    at_ms: now_ms.saturating_add(u64::from(delay)),
                    interval_ms: (kind == ServiceKind::Scheduled).then_some(u64::from(interval)),
                    required,
                    network,
                    timeout_ms: u64::from(timeout),
                };
                self.supervisor
                    .register(key, kind, work, grants.policy(false))
                    .map_err(|error| match error {
                        Error::Full | Error::Duplicate => Status::Capacity,
                        Error::Invalid => Status::Invalid,
                    })?;
                self.jobs.push(Job {
                    id,
                    subject,
                    key,
                    registration: bytes.try_into().map_err(|_| Status::Invalid)?,
                    pending: None,
                    token: None,
                    remove: false,
                    required,
                    eligible: grants.can_request_in_service(required),
                    timeout_ms: u64::from(timeout),
                    deadline_ms: 0,
                });
                Ok(Vec::new())
            }
            Permission::PreventSleep if bytes.len() == 8 => {
                let service = u32::from_le_bytes(bytes[..4].try_into().unwrap());
                let duration = u32::from_le_bytes(bytes[4..].try_into().unwrap());
                let key = Key {
                    app: subject.identity,
                    service,
                };
                if !self.jobs.iter().any(|job| {
                    job.id == id && job.subject == subject && job.key == key && !job.remove
                }) {
                    return Err(Status::Invalid);
                }
                self.supervisor
                    .set_policy(subject.identity, grants.policy(false));
                if duration == 0 {
                    if self.supervisor.release_hold(key) {
                        Ok(Vec::new())
                    } else {
                        Err(Status::Invalid)
                    }
                } else if self.supervisor.hold_for_owner(
                    key,
                    now_ms,
                    u64::from(duration),
                    (self.owner == Some(id)).then_some(subject.identity),
                ) {
                    Ok(Vec::new())
                } else {
                    Err(Status::Denied)
                }
            }
            _ => Err(Status::Invalid),
        }
    }

    /// Called for every visibility change, including hiding behind an overlay.
    pub(super) fn owner_changed(&mut self, owner: Option<UserAppId>) {
        self.owner = owner;
        let identity = owner.and_then(|id| {
            self.jobs
                .iter()
                .find(|job| job.id == id && !job.remove)
                .map(|job| job.subject.identity)
        });
        self.supervisor.owner_changed(identity);
    }

    /// Refresh cached scheduling decisions at the permission commit boundary.
    /// Dispatch and resource operations also check durable grants before use.
    pub(super) fn policy_changed(&mut self, subject: Subject, grants: &Grants) {
        let policy = grants.policy(false);
        for job in self
            .jobs
            .iter_mut()
            .filter(|j| j.subject == subject && !j.remove)
        {
            job.eligible = grants.can_request_in_service(job.required);
            if !job.eligible {
                cancel_pending(job);
                job.token = None;
            } else if let Some(pending) = &mut job.pending {
                pending.deferred = None;
                pending.waiting_for_network = false;
            }
        }
        self.supervisor.set_policy(subject.identity, policy);
    }

    /// Drive bounded cooperative turns without opening NVS on every idle tick.
    pub(super) fn poll(
        &mut self,
        store: &AppStore,
        now_ms: u64,
        asleep: bool,
        network_ready: bool,
        owner: Option<UserAppId>,
        sensor: &mut impl Link,
    ) {
        if asleep {
            self.paused = true;
            for job in &mut self.jobs {
                cancel_pending(job);
                job.token = None;
            }
            self.supervisor.pause_all();
            return;
        }
        self.paused = false;
        // Reap at most one completion/consent wait per job each tick.
        for index in 0..self.jobs.len() {
            self.progress(store, index, now_ms, network_ready, sensor);
        }
        // Poll once: cleanup and dispatch remain bounded even if many jobs are due.
        let action = self
            .supervisor
            .poll_with_owner(now_ms, network_ready, |key| {
                self.jobs.iter().any(|job| {
                    job.key == key && Some(job.id) == owner && job.eligible && !job.remove
                })
            });
        match action {
            Some(Action::Cleanup { key }) => {
                if let Some(index) = self.jobs.iter().position(|job| job.key == key) {
                    cancel_pending(&mut self.jobs[index]);
                    self.jobs[index].token = None;
                    if self.jobs[index].remove && self.supervisor.remove(key) {
                        self.jobs.swap_remove(index);
                    }
                }
            }
            Some(Action::Dispatch { key, token }) => {
                let Some(index) = self
                    .jobs
                    .iter()
                    .position(|job| job.key == key && !job.remove)
                else {
                    self.supervisor.complete(key, token, now_ms, false);
                    return;
                };
                let job = &mut self.jobs[index];
                job.token = Some(token);
                job.deadline_ms = now_ms.saturating_add(job.timeout_ms);
                let image = store
                    .load_installed(job.id)
                    .ok()
                    .flatten()
                    .filter(|app| app.subject() == job.subject)
                    .map(|app| app.image);
                // Refresh policy immediately before executing a dispatched turn.
                let grants = GrantStore::open()
                    .and_then(|store| store.load(job.subject))
                    .ok();
                let eligible = grants.as_ref().is_some_and(|grants| {
                    let policy = grants.policy(false);
                    let required = job.required | Permission::BackgroundExecution.bit();
                    grants.can_request_in_service(job.required)
                        && (policy.always & required == required || Some(job.id) == owner)
                });
                if image.is_none() {
                    job.remove = true;
                    self.supervisor.stop(key);
                    job.token = None;
                    return;
                }
                if !eligible {
                    if let Some(grants) = grants {
                        self.supervisor
                            .set_policy(job.subject.identity, grants.policy(false));
                    } else {
                        self.supervisor.stop(key);
                        job.remove = true;
                    }
                    job.token = None;
                    return;
                }
                let result = image
                    .ok_or(())
                    .and_then(|image| wasm::start_service(&image, key.service).map_err(|_| ()));
                match result {
                    Ok((handle, turn)) => self.accept_turn(index, handle, turn, now_ms),
                    Err(()) => {
                        self.supervisor.complete(key, token, now_ms, false);
                        job.token = None;
                    }
                }
            }
            None => {}
        }
        // Remove stopped jobs without a pending cleanup action.
        let mut i = 0;
        while i < self.jobs.len() {
            if (self.jobs[i].remove || !self.supervisor.registered(self.jobs[i].key))
                && self.supervisor.remove(self.jobs[i].key)
            {
                self.jobs.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn accept_turn(&mut self, index: usize, handle: Handle, turn: Turn, now_ms: u64) {
        let job = &mut self.jobs[index];
        let Some(token) = job.token else {
            wasm::cancel(handle);
            return;
        };
        match turn {
            Turn::Complete(output) => {
                self.supervisor.complete(
                    job.key,
                    token,
                    now_ms,
                    output.value == 0 && output.toast.is_none() && output.page.is_none(),
                );
                job.token = None;
            }
            Turn::Pending {
                request,
                page,
                toast,
                ..
            } => {
                if page.is_some() || toast.is_some() {
                    wasm::cancel(handle);
                    self.supervisor.complete(job.key, token, now_ms, false);
                    job.token = None;
                    return;
                }
                job.pending = Some(Pending {
                    handle,
                    request,
                    worker: None,
                    deferred: None,
                    dismissed: false,
                    waiting_for_network: false,
                });
            }
        }
    }

    fn progress(
        &mut self,
        store: &AppStore,
        index: usize,
        now_ms: u64,
        network_ready: bool,
        sensor: &mut impl Link,
    ) {
        let job = &mut self.jobs[index];
        if !job.eligible || job.remove || now_ms >= job.deadline_ms {
            return;
        }
        let Some(pending) = &mut job.pending else {
            return;
        };
        // Policy edits clear the waiting flags. Recheck durable grants and
        // the installation at dispatch, after the radio is ready.
        if pending.deferred.is_some() || (pending.waiting_for_network && !network_ready) {
            return;
        }
        pending.waiting_for_network = false;
        if pending.worker.is_none()
            && pending.request.operation == Permission::Bluetooth
            && sensor.busy()
        {
            return;
        }
        let completed = if let Some(worker) = &pending.worker {
            match worker.response.try_recv() {
                Ok(result) => Some(result),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Some(Err(Status::Failed)),
            }
        } else {
            None
        };
        // A pending operation does not reverify the package every frame. Verify
        // only when it is about to start, complete, or deliver cancellation.
        if pending.worker.is_some() && completed.is_none() {
            return;
        }
        let scope = match access::scope(&pending.request) {
            Ok(scope) => scope,
            Err(status) => {
                self.deliver(store, index, Err(status), now_ms);
                return;
            }
        };
        let grants = match GrantStore::open().and_then(|store| store.load(job.subject)) {
            Ok(grants) => grants,
            Err(_) => {
                self.deliver(store, index, Err(Status::Failed), now_ms);
                return;
            }
        };
        let permission = pending.request.operation;
        if permission == Permission::BackgroundExecution || permission == Permission::PreventSleep {
            self.deliver(store, index, Err(Status::Unsupported), now_ms);
            return;
        }
        if job.required & permission.bit() == 0 {
            self.deliver(store, index, Err(Status::Denied), now_ms);
            return;
        }
        let access = grants.access(permission, scope, false);
        if !pending.dismissed
            && completed.is_none()
            && matches!(access, Access::Deferred | Access::Ask)
        {
            pending.deferred = Some(scope);
            return;
        }
        let fresh = store
            .load_installed(job.id)
            .ok()
            .flatten()
            .is_some_and(|app| app.subject() == job.subject);
        if !fresh {
            job.remove = true;
            job.eligible = false;
            cancel_pending(job);
            self.supervisor.stop(job.key);
            return;
        }
        if pending.dismissed {
            self.deliver(store, index, Err(Status::Cancelled), now_ms);
            return;
        }
        match access {
            Access::Allowed => {
                pending.deferred = None;
                if let Some(result) = completed {
                    self.deliver(store, index, result, now_ms);
                } else if !network_ready
                    && matches!(permission, Permission::Internet | Permission::LocalNetwork)
                {
                    // This request passed scope, consent and installation checks.
                    // Hold it out of the worker pool until the host resumes Wi-Fi.
                    pending.waiting_for_network = true;
                } else {
                    if let Scope::Peer(peer) = scope
                        && sensor.restoring(peer)
                    {
                        return;
                    }
                    match Operation::start(
                        &mut self.workers,
                        job.id,
                        job.subject,
                        &pending.request,
                        false,
                        job.deadline_ms,
                    ) {
                        Ok(operation) => pending.worker = Some(operation),
                        Err(status) => self.deliver(store, index, Err(status), now_ms),
                    }
                }
            }
            Access::Denied => self.deliver(store, index, Err(Status::Denied), now_ms),
            Access::Deferred | Access::Ask => {
                // Discard any result obtained under a previous scope/grant.
                pending.worker = None;
                pending.deferred = Some(scope);
            }
        }
    }

    fn deliver(
        &mut self,
        store: &AppStore,
        index: usize,
        mut result: Result<Vec<u8>, Status>,
        now_ms: u64,
    ) {
        let job = &mut self.jobs[index];
        if !store
            .load_installed(job.id)
            .ok()
            .flatten()
            .is_some_and(|app| app.subject() == job.subject)
        {
            job.remove = true;
            job.eligible = false;
            cancel_pending(job);
            self.supervisor.stop(job.key);
            return;
        }
        if result.is_ok() {
            let allowed = job
                .pending
                .as_ref()
                .and_then(|pending| {
                    let scope = access::scope(&pending.request).ok()?;
                    let grants = GrantStore::open()
                        .and_then(|store| store.load(job.subject))
                        .ok()?;
                    Some(grants.access(pending.request.operation, scope, false) == Access::Allowed)
                })
                .unwrap_or(false);
            if !allowed {
                result = Err(Status::Denied);
            }
        }
        let Some(pending) = job.pending.take() else {
            return;
        };
        let (status, data) = match result {
            Ok(data) => (Status::Success, data),
            Err(status) => (status, Vec::new()),
        };
        let response = Response::new(pending.request.id, status, &data)
            .or_else(|| Response::new(pending.request.id, Status::Capacity, &[]))
            .unwrap();
        match wasm::resume(pending.handle, response) {
            Ok(turn) => self.accept_turn(index, pending.handle, turn, now_ms),
            Err(_) => {
                if let Some(token) = job.token.take() {
                    self.supervisor.complete(job.key, token, now_ms, false);
                }
            }
        }
    }

    /// Invalidate cached owners after package installation, replacement or removal.
    pub(super) fn packages_changed(&mut self, store: &AppStore) {
        for job in &mut self.jobs {
            if !store
                .load_installed(job.id)
                .ok()
                .flatten()
                .is_some_and(|app| app.subject() == job.subject)
            {
                job.remove = true;
                job.eligible = false;
                cancel_pending(job);
                self.supervisor.stop(job.key);
            }
        }
    }

    /// Return one deferred operation for presentation when the app is opened.
    pub(super) fn deferred(&self, id: UserAppId) -> Option<(Subject, Permission, Scope)> {
        self.jobs
            .iter()
            .filter(|job| job.id == id && !job.remove && job.eligible)
            .find_map(|job| {
                let pending = job.pending.as_ref()?;
                if pending.dismissed {
                    return None;
                }
                Some((job.subject, pending.request.operation, pending.deferred?))
            })
    }

    /// Back dismisses one deferred request; the guest receives Cancelled.
    pub(super) fn dismiss(&mut self, id: UserAppId) {
        if let Some(pending) = self
            .jobs
            .iter_mut()
            .filter(|job| job.id == id && !job.remove && job.eligible)
            .filter_map(|job| job.pending.as_mut())
            .find(|pending| pending.deferred.is_some() && !pending.dismissed)
        {
            pending.dismissed = true;
            pending.deferred = None;
        }
    }

    pub(super) fn running(&self, id: UserAppId) -> bool {
        self.jobs
            .iter()
            .any(|job| job.id == id && !job.remove && self.supervisor.registered(job.key))
    }

    pub(super) fn revoke(&mut self, id: UserAppId) {
        for job in self.jobs.iter_mut().filter(|job| job.id == id) {
            job.remove = true;
            cancel_pending(job);
            self.supervisor.stop(job.key);
        }
    }
    pub(super) fn blocks_sleep(&self, now_ms: u64) -> bool {
        !self.paused && self.supervisor.blocks_sleep(now_ms)
    }
    #[cfg(feature = "trmnl-x")]
    pub(super) fn next_wake(&self, now_ms: u64) -> Option<mintley::os::power::WakeJob> {
        use mintley::os::power::WakeJob;

        if self.paused {
            return None;
        }
        let scheduled = self.supervisor.next_wake(now_ms);
        let due_network = scheduled.is_some_and(|wake| wake.at_ms <= now_ms && wake.network);
        let mut pending_wake = None;
        for job in &self.jobs {
            if !job.eligible || job.remove || job.deadline_ms <= now_ms {
                continue;
            }
            let Some(pending) = job
                .pending
                .as_ref()
                .filter(|pending| pending.deferred.is_none())
            else {
                continue;
            };
            // Finish runnable turns before sleeping, without masking a due network job.
            let wake = pending_wake.get_or_insert(WakeJob {
                at_ms: now_ms,
                network: due_network,
            });
            wake.network |= pending.waiting_for_network;
        }
        pending_wake.or(scheduled)
    }
}

fn cancel_pending(job: &mut Job) {
    if let Some(pending) = job.pending.take() {
        drop(pending.worker);
        wasm::cancel(pending.handle);
    }
}
