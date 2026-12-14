//! Foreground-only permission prompts for the built-in TRMNL service.
use crate::reports::{self, Event};
use mintley::os::{
    apps::AppId,
    permissions::{Access, Choice, Permission, Prompt, Scope},
};
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};

struct State {
    sequence: u64,
    pending: Option<Prompt>,
    approved: Option<u64>,
    wake: Option<Box<dyn Fn() + Send + Sync>>,
    suppressed: bool,
}
static STATE: Mutex<State> = Mutex::new(State {
    sequence: 0,
    pending: None,
    approved: None,
    wake: None,
    suppressed: false,
});
static FOREGROUND: AtomicBool = AtomicBool::new(false);

pub(crate) fn foreground() -> bool {
    FOREGROUND.load(Ordering::SeqCst)
}

pub(crate) fn set_foreground(active: bool) {
    FOREGROUND.store(active, Ordering::SeqCst);
    if !active {
        cancel_request();
    }
}

/// A source, account or owner change invalidates both unanswered prompts
/// and approvals the player has not consumed yet.
pub(crate) fn cancel_request() {
    if let Some(prompt) = STATE.lock().ok().and_then(|mut state| {
        state.approved = None;
        state.pending.take()
    }) {
        reports::publish(Event::DismissPermission(prompt.token));
    }
}

pub(crate) fn set_waker(wake: impl Fn() + Send + Sync + 'static) {
    if let Ok(mut state) = STATE.lock() {
        state.wake = Some(Box::new(wake));
    }
}

pub(crate) fn user_action() {
    if let Ok(mut state) = STATE.lock() {
        state.suppressed = false;
    }
}

/// A Settings change must also revoke an already scheduled radio wake.
pub(crate) fn policy_changed() {
    cancel_request();
    if let Ok(state) = STATE.lock() {
        if let Some(wake) = &state.wake {
            wake();
        }
    }
}

fn scope(permission: Permission) -> Scope {
    match permission {
        Permission::DeviceInformation => Scope::TrmnlCloud,
        _ => Scope::App,
    }
}

/// Read only on demand. Rendering a status page must never trigger consent.
pub(crate) fn cloud_address(active: bool) -> Option<[u8; 6]> {
    let grants = crate::os::app_runtime::access::trmnl_grants().ok()?;
    let permission = Permission::DeviceInformation;
    if grants.access(permission, scope(permission), active && foreground()) != Access::Allowed {
        return None;
    }
    crate::drivers::identity::device_mac()
}

/// Only a newly created prompt can register a continuation. A denied or
/// already pending request must not capture another action's answer.
pub(crate) enum Authorization {
    Allowed,
    Waiting(u64),
    Blocked,
}

/// Read the decision independently of the bounded wake queue. A missed
/// wake means the worker already has a command to process.
pub(crate) fn take_answer(token: u64) -> Option<bool> {
    let Ok(mut state) = STATE.lock() else {
        return Some(false);
    };
    if state.pending.is_some_and(|p| p.token == token) {
        return None;
    }
    Some(state.approved.take() == Some(token) && foreground())
}

pub(crate) fn allows(permission: Permission, foreground: bool) -> bool {
    matches!(request(permission, foreground), Authorization::Allowed)
}

pub(crate) fn request(permission: Permission, foreground: bool) -> Authorization {
    use Authorization::*;
    let foreground = foreground && FOREGROUND.load(Ordering::SeqCst);
    let Ok(grants) = crate::os::app_runtime::access::trmnl_grants() else {
        return Blocked;
    };
    match grants.access(permission, scope(permission), foreground) {
        Access::Allowed => Allowed,
        Access::Ask if foreground => {
            let Ok(mut state) = STATE.lock() else {
                return Blocked;
            };
            if !FOREGROUND.load(Ordering::SeqCst) {
                return Blocked;
            }
            if state.pending.is_none() && !state.suppressed {
                state.sequence = (state.sequence.wrapping_add(1)) & !(1u64 << 63);
                if state.sequence == 0 {
                    state.sequence = 1;
                }
                let prompt = Prompt {
                    token: state.sequence | (1u64 << 63),
                    app: AppId::Trmnl,
                    permission,
                    scope: scope(permission),
                };
                state.pending = Some(prompt);
                drop(state);
                reports::publish(Event::Permission(prompt));
                return Waiting(prompt.token);
            }
            Blocked
        }
        _ => Blocked,
    }
}

/// Consume only the matching foreground prompt. A persisted decision wakes the
/// player so it can re-check authorization before retrying its operation.
pub(crate) fn answer(token: u64, choice: Choice) -> bool {
    let Ok(mut state) = STATE.lock() else {
        return false;
    };
    let Some(prompt) = state.pending else {
        return false;
    };
    if prompt.token != token || !FOREGROUND.load(Ordering::SeqCst) {
        return false;
    }
    state.pending = None;
    let saved = choice != Choice::Back
        && crate::os::app_runtime::access::trmnl_grants().is_ok_and(|mut grants| {
            grants.access(prompt.permission, prompt.scope, true) == Access::Ask
                && grants.choose(prompt.permission, prompt.scope, choice)
                && crate::os::app_runtime::access::save_trmnl(&grants).is_ok()
        });
    state.suppressed = !saved;
    state.approved = (saved && choice != Choice::Deny).then_some(token);
    if let Some(wake) = &state.wake {
        wake();
    }
    saved || choice == Choice::Back
}
