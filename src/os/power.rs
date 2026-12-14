//! Light-sleep scheduling for a retained, minute-resolution display.

mod services;
pub use services::{ServiceWakes, WakeSource};

const IDLE_MS: u64 = 30_000;
const MIN_SLEEP_MS: u64 = 500;
const MINUTE: u64 = 60_000;

/// Wall-clock time of the next app refresh, if the app can currently run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WakeJob {
    pub at_ms: u64,
    pub network: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServicePower {
    pub next: Option<WakeJob>,
    pub held: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SleepPlan {
    pub delay_ms: u64,
    pub resume_wifi: bool,
}

#[derive(Default)]
pub struct Idle {
    awake_until: u64,
}

impl Idle {
    pub fn activity(&mut self, monotonic_ms: u64) {
        self.awake_until = monotonic_ms.saturating_add(IDLE_MS);
    }

    /// Briefly defer sleep for a busy peripheral, without treating it as user input.
    pub fn defer(&mut self, monotonic_ms: u64) {
        self.awake_until = self.awake_until.max(monotonic_ms.saturating_add(1_000));
    }

    /// Keep input and explicit sleep separate from the adjustable wall clock.
    /// A timer wake updates the display without starting another idle period.
    pub fn plan(
        &self,
        monotonic_ms: u64,
        now: u64,
        next_timer: Option<u64>,
        explicit: bool,
        clock_visible: bool,
        job: Option<WakeJob>,
    ) -> Option<SleepPlan> {
        self.plan_with_holds(
            monotonic_ms,
            now,
            next_timer,
            explicit,
            clock_visible,
            ServicePower {
                next: job,
                held: false,
            },
        )
    }

    /// Automatic standby waits for service holds; explicit sleep overrides them.
    pub fn plan_with_holds(
        &self,
        monotonic_ms: u64,
        now: u64,
        next_timer: Option<u64>,
        explicit: bool,
        clock_visible: bool,
        services: ServicePower,
    ) -> Option<SleepPlan> {
        if !explicit && (services.held || monotonic_ms < self.awake_until) {
            return None;
        }
        // No minute wake for an invisible or unset clock. Recheck at least
        // hourly even if a fullscreen frame has no scheduled work.
        let mut wait = if clock_visible {
            MINUTE - now % MINUTE
        } else {
            60 * MINUTE
        };
        if let Some(timer) = next_timer {
            wait = wait.min(timer.saturating_sub(now));
        }
        let mut resume_wifi = false;
        if let Some(job) = services.next
            && job.at_ms.saturating_sub(now) <= wait
        {
            wait = job.at_ms.saturating_sub(now);
            resume_wifi = job.network;
        }
        (wait >= MIN_SLEEP_MS).then_some(SleepPlan {
            delay_ms: wait,
            resume_wifi,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/os/power.rs"]
mod tests;
