//! Light-sleep scheduling for a retained, minute-resolution display.

const IDLE_MS: u64 = 30_000;
const MIN_SLEEP_MS: u64 = 500;
const MINUTE: u64 = 60_000;

#[derive(Default)]
pub struct Idle {
    awake_until: u64,
}

impl Idle {
    pub fn activity(&mut self, monotonic_ms: u64) {
        self.awake_until = monotonic_ms.saturating_add(IDLE_MS);
    }

    /// Keep input and explicit sleep separate from the adjustable wall clock.
    /// A timer wake updates the display without starting another idle period.
    pub fn sleep_ms(
        &self,
        monotonic_ms: u64,
        now: u64,
        next_timer: Option<u64>,
        explicit: bool,
    ) -> Option<u64> {
        if !explicit && monotonic_ms < self.awake_until {
            return None;
        }
        let minute = MINUTE - now % MINUTE;
        let wait = next_timer.map_or(minute, |due| minute.min(due.saturating_sub(now)));
        (wait >= MIN_SLEEP_MS).then_some(wait)
    }
}

#[cfg(test)]
#[path = "../../tests/os/power.rs"]
mod tests;
