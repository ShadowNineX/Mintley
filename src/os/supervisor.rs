//! Bounded background work scheduling. The host owns execution and performs each
//! returned action synchronously before polling again.
use crate::power::WakeJob;
use mintley_api::Permission;

pub type AppId = [u8; 32];
pub const BACKGROUND: u16 = Permission::BackgroundExecution.bit();
pub const PREVENT_SLEEP: u16 = Permission::PreventSleep.bit();
pub const INTERNET: u16 = Permission::Internet.bit();
pub const LOCAL_NETWORK: u16 = Permission::LocalNetwork.bit();
const MAX_HOLD_MS: u64 = 300_000;
const MAX_RUN_MS: u64 = 300_000;
const MIN_INTERVAL_MS: u64 = 1_000;
const MAX_RETRIES: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub app: AppId,
    pub service: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceKind {
    Short,
    Ongoing,
    Scheduled,
}
/// Masks are supplied from trusted installed-package declarations and grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    pub declared: u16,
    pub while_open: u16,
    pub always: u16,
    pub foreground: bool,
}
impl Policy {
    fn allows(self, required: u16) -> bool {
        let grants = self.always | if self.foreground { self.while_open } else { 0 };
        let required = required | if self.foreground { 0 } else { BACKGROUND };
        self.declared & required == required && grants & required == required
    }
}
/// `at_ms` and `timeout_ms` use the host's scheduling clock. The host must
/// update schedules when that clock is adjusted. A network job must require an
/// appropriate network permission; callers decide whether it uses Wi-Fi.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Work {
    pub at_ms: u64,
    pub interval_ms: Option<u64>,
    pub required: u16,
    pub network: bool,
    pub timeout_ms: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Full,
    Duplicate,
    Invalid,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Dispatch { key: Key, token: u64 },
    Cleanup { key: Key },
}
#[derive(Clone, Copy)]
struct Entry {
    key: Key,
    kind: ServiceKind,
    work: Work,
    policy: Policy,
    active: bool,
    started: bool,
    cleanup: bool,
    stopped: bool,
    done: bool,
    token: u64,
    deadline: u64,
    failures: u8,
    hold_until: u64,
    hold_while_open: bool,
}

/// Fixed-capacity manager; no allocation or unbounded retry queue.
pub struct Supervisor<const N: usize> {
    entries: [Option<Entry>; N],
    sequence: u64,
}
impl<const N: usize> Default for Supervisor<N> {
    fn default() -> Self {
        Self::new()
    }
}
impl<const N: usize> Supervisor<N> {
    pub const fn new() -> Self {
        Self {
            entries: [None; N],
            sequence: 0,
        }
    }
    pub fn register(
        &mut self,
        key: Key,
        kind: ServiceKind,
        work: Work,
        policy: Policy,
    ) -> Result<(), Error> {
        if work.timeout_ms == 0
            || work.timeout_ms > MAX_RUN_MS
            || work
                .interval_ms
                .is_some_and(|interval| interval < MIN_INTERVAL_MS)
            || (kind == ServiceKind::Scheduled) != work.interval_ms.is_some()
            || (work.network && work.required & (INTERNET | LOCAL_NETWORK) == 0)
        {
            return Err(Error::Invalid);
        }
        if self.entries.iter().flatten().any(|e| e.key == key) {
            return Err(Error::Duplicate);
        }
        let slot = self
            .entries
            .iter_mut()
            .find(|e| e.is_none())
            .ok_or(Error::Full)?;
        *slot = Some(Entry {
            key,
            kind,
            work,
            policy,
            active: false,
            started: false,
            cleanup: false,
            stopped: false,
            done: false,
            token: 0,
            deadline: 0,
            failures: 0,
            hold_until: 0,
            hold_while_open: false,
        });
        Ok(())
    }
    pub fn set_policy(&mut self, app: AppId, policy: Policy) {
        for e in self
            .entries
            .iter_mut()
            .flatten()
            .filter(|e| e.key.app == app)
        {
            e.policy = policy;
            if !policy.allows(e.work.required) && e.active {
                e.active = false;
                e.cleanup = true;
                e.hold_until = 0;
            }
            if !Self::hold_allowed(e, e.hold_while_open) {
                e.hold_until = 0;
            }
        }
    }
    /// A user stop persists until the host removes and explicitly re-registers it.
    pub fn stop(&mut self, key: Key) -> bool {
        if let Some(e) = self.entries.iter_mut().flatten().find(|e| e.key == key) {
            e.stopped = true;
            e.hold_until = 0;
            if e.active {
                e.active = false;
                e.cleanup = true;
            }
            true
        } else {
            false
        }
    }
    /// Replace the due time of an idle service without bypassing a user stop.
    pub fn reschedule(&mut self, key: Key, at_ms: u64) -> bool {
        let Some(e) = self.entries.iter_mut().flatten().find(|e| e.key == key) else {
            return false;
        };
        if e.active || e.cleanup || e.stopped {
            return false;
        }
        e.work.at_ms = at_ms;
        e.done = false;
        e.failures = 0;
        true
    }
    /// Preserve remaining durations when the scheduling clock changes.
    pub fn rebase_clock(&mut self, old_now_ms: u64, new_now_ms: u64) {
        for e in self.entries.iter_mut().flatten() {
            e.work.at_ms = new_now_ms.saturating_add(e.work.at_ms.saturating_sub(old_now_ms));
            if e.active && !e.started {
                e.deadline = new_now_ms.saturating_add(e.deadline.saturating_sub(old_now_ms));
            }
        }
    }
    /// Remove only after cleanup has been delivered.
    pub fn remove(&mut self, key: Key) -> bool {
        if let Some(slot) = self.entries.iter_mut().find(|s| {
            s.as_ref()
                .is_some_and(|e| e.key == key && !e.active && !e.cleanup)
        }) {
            *slot = None;
            true
        } else {
            false
        }
    }
    pub fn poll(&mut self, now_ms: u64) -> Option<Action> {
        self.poll_with_owner(now_ms, true, |_| false)
    }

    /// An already awake, visible owner may resume a due job to discover the
    /// exact resource it needs. Keep normal grants mandatory for timer wakes,
    /// holds and every privileged request made during the resulting turn.
    /// While the network is starting, leave network jobs due without starting
    /// their deadlines. Local work and cleanup can still proceed.
    pub fn poll_with_owner(
        &mut self,
        now_ms: u64,
        network_ready: bool,
        may_request: impl Fn(Key) -> bool,
    ) -> Option<Action> {
        for e in self.entries.iter_mut().flatten() {
            if e.active && !e.started && now_ms >= e.deadline {
                e.active = false;
                e.cleanup = true;
                e.hold_until = 0;
                Self::failed(e, now_ms);
            }
            if e.cleanup {
                e.cleanup = false;
                return Some(Action::Cleanup { key: e.key });
            }
        }
        for e in self.entries.iter_mut().flatten() {
            if !e.active
                && !e.stopped
                && !e.done
                && e.work.at_ms <= now_ms
                && (network_ready || !e.work.network)
                && (e.policy.allows(e.work.required)
                    || (e.policy.always & BACKGROUND != 0
                        && e.policy.declared & e.work.required == e.work.required
                        && e.policy.while_open & e.work.required == 0
                        && may_request(e.key)))
            {
                self.sequence = self.sequence.wrapping_add(1);
                if self.sequence == 0 {
                    self.sequence = 1;
                }
                e.active = true;
                e.started = false;
                e.token = self.sequence;
                e.deadline = now_ms.saturating_add(e.work.timeout_ms);
                return Some(Action::Dispatch {
                    key: e.key,
                    token: e.token,
                });
            }
        }
        None
    }
    fn failed(e: &mut Entry, now: u64) {
        e.failures = e.failures.saturating_add(1);
        if e.failures <= MAX_RETRIES {
            e.work.at_ms = now.saturating_add(1_000u64 << (e.failures - 1));
        } else if let Some(interval) = e.work.interval_ms {
            e.failures = 0;
            e.work.at_ms = now.saturating_add(interval);
        } else {
            e.done = true;
        }
    }
    /// A successful ongoing start stays active until stopped or revoked.
    pub fn complete(&mut self, key: Key, token: u64, now_ms: u64, success: bool) -> bool {
        let Some(e) = self
            .entries
            .iter_mut()
            .flatten()
            .find(|e| e.key == key && e.active && e.token == token)
        else {
            return false;
        };
        if success && e.kind == ServiceKind::Ongoing {
            e.started = true;
            return true;
        }
        e.active = false;
        e.hold_until = 0;
        if success {
            e.failures = 0;
            if let Some(interval) = e.work.interval_ms {
                e.work.at_ms = now_ms.saturating_add(interval);
            } else {
                e.done = true;
            }
        } else {
            e.cleanup = true;
            Self::failed(e, now_ms);
        }
        true
    }
    /// Earliest eligible work, coalescing radio needs at the same deadline.
    pub fn next_wake(&self, now_ms: u64) -> Option<WakeJob> {
        let mut result: Option<WakeJob> = None;
        for e in self.entries.iter().flatten() {
            if e.stopped || e.done || !e.policy.allows(e.work.required) || e.cleanup {
                continue;
            }
            let (at_ms, network) = if e.active {
                if e.started {
                    continue;
                }
                (e.deadline, false)
            } else {
                (e.work.at_ms.max(now_ms), e.work.network)
            };
            match &mut result {
                None => result = Some(WakeJob { at_ms, network }),
                Some(job) if at_ms < job.at_ms => *job = WakeJob { at_ms, network },
                Some(job) if at_ms == job.at_ms => job.network |= network,
                _ => {}
            }
        }
        result
    }
    fn hold_allowed(e: &Entry, while_open: bool) -> bool {
        let background = e.work.required | BACKGROUND;
        let all = background | PREVENT_SLEEP;
        e.policy.declared & all == all
            && e.policy.always & background == background
            && if while_open {
                (e.policy.always | e.policy.while_open) & PREVENT_SLEEP != 0
            } else {
                e.policy.always & PREVENT_SLEEP != 0
            }
    }

    /// Renew a hold backed by Always grants, independent of the visible owner.
    pub fn hold(&mut self, key: Key, monotonic_ms: u64, duration_ms: u64) -> bool {
        self.hold_for_owner(key, monotonic_ms, duration_ms, None)
    }

    /// The host must pass the identity of the currently visible owner. A
    /// While open hold is temporary; the host must report every owner change.
    pub fn hold_for_owner(
        &mut self,
        key: Key,
        monotonic_ms: u64,
        duration_ms: u64,
        owner: Option<AppId>,
    ) -> bool {
        let Some(e) = self.entries.iter_mut().flatten().find(|e| e.key == key) else {
            return false;
        };
        if e.kind != ServiceKind::Ongoing
            || !e.active
            || !e.started
            || duration_ms == 0
            || duration_ms > MAX_HOLD_MS
        {
            return false;
        }
        let temporary = !Self::hold_allowed(e, false);
        if (temporary && owner != Some(key.app)) || !Self::hold_allowed(e, temporary) {
            return false;
        }
        e.hold_until = monotonic_ms.saturating_add(duration_ms);
        e.hold_while_open = temporary;
        true
    }

    /// Drop temporary holds on hide or owner change; they never revive on return.
    pub fn owner_changed(&mut self, owner: Option<AppId>) {
        for e in self.entries.iter_mut().flatten() {
            if e.hold_while_open && owner != Some(e.key.app) {
                e.hold_until = 0;
                e.hold_while_open = false;
            }
        }
    }
    /// Release a wake hold without stopping the service.
    pub fn release_hold(&mut self, key: Key) -> bool {
        let Some(e) = self.entries.iter_mut().flatten().find(|e| e.key == key) else {
            return false;
        };
        e.hold_until = 0;
        true
    }

    /// True while a service turn is executing or an ongoing service is started.
    pub fn running(&self, key: Key) -> bool {
        self.entries
            .iter()
            .flatten()
            .any(|e| e.key == key && e.active && !e.stopped)
    }

    /// Settings must allow an owner to stop a schedule between dispatches.
    pub fn registered(&self, key: Key) -> bool {
        self.entries
            .iter()
            .flatten()
            .any(|e| e.key == key && !e.stopped && !e.done)
    }

    /// Suspend active turns and clear holds for explicit user sleep.
    /// Idle schedules are retained and become eligible again after waking.
    pub fn pause_all(&mut self) {
        for e in self.entries.iter_mut().flatten() {
            e.active = false;
            e.started = false;
            e.cleanup = false;
            e.hold_until = 0;
        }
    }
    pub fn blocks_sleep(&self, monotonic_ms: u64) -> bool {
        self.entries
            .iter()
            .flatten()
            .any(|e| e.active && e.hold_until > monotonic_ms)
    }
}

#[cfg(test)]
#[path = "../../tests/os/supervisor.rs"]
mod tests;
