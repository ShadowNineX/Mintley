//! Mintley's native Clock. The host supplies wall time, elapsed time and storage.
//! Live timers use elapsed time. UTC deadlines allow recovery after a reboot.
mod app;
mod controls;
mod state;
mod view;

use core::time::Duration;
use mintley_api::native::{
    clock::{TimeFormat, valid_time},
    status::DeviceStatus,
};

pub use app::App;
pub use mintley_api::native::clock::View;
pub use state::State;

const SLOTS: usize = 4;
const SNOOZE_MS: u64 = 300_000;
const ALARM_FLASH_MS: u64 = 5_000;
const MINUTE: u64 = 60_000;
const CITIES: [(&str, i32); 8] = [
    ("UTC", 0),
    ("Kolkata", 330),
    ("Tokyo", 540),
    ("Singapore", 480),
    ("Dubai", 240),
    ("Nairobi", 180),
    ("São Paulo", -180),
    ("Honolulu", -600),
];

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    #[default]
    Clock,
    Alarms,
    Timer,
    Stopwatch,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    #[default]
    Tabs,
    World,
    AlarmEdit(usize),
    Presets(usize),
    TimerEdit(usize),
    Countdown,
    Stopwatch,
}

#[derive(Default)]
struct Stopwatch {
    started: Option<u64>,
    elapsed: u64,
    lap_count: u32,
    laps: [u64; 3],
}

impl Stopwatch {
    fn time(&self, ms: u64) -> u64 {
        self.elapsed
            .saturating_add(self.started.map_or(0, |t| ms.saturating_sub(t)))
    }
}

#[derive(Default)]
pub struct Clock {
    state: State,
    format: TimeFormat,
    last_flash: Option<u64>,
    changed: bool,
    active: Option<usize>,
    tab: Tab,
    mode: Mode,
    selected: usize,
    draft: u32,
    tens: Option<u32>,
    watch: Stopwatch,
    utc: u64,
    ms: u64,
    local: Option<(u32, u16)>,
    ends: [Option<u64>; SLOTS],
}

impl Clock {
    pub fn time_format(&self) -> TimeFormat {
        self.format
    }

    pub fn set_format(&mut self, format: TimeFormat) {
        if format != self.format {
            self.format = format;
            if let Mode::AlarmEdit(field) = &mut self.mode {
                self.tens = None;
                *field = (*field).min(1);
            }
        }
    }

    pub fn restore(&mut self, state: State) {
        *self = Self {
            state,
            format: self.format,
            active: (state.pending != 0).then(|| state.pending.trailing_zeros() as usize),
            ..Self::default()
        };
    }

    pub fn take_save(&mut self) -> Option<State> {
        std::mem::take(&mut self.changed).then_some(self.state)
    }

    pub fn alert(&self) -> bool {
        self.state.pending != 0
    }

    pub fn alert_shown(&self) -> bool {
        self.last_flash.is_some()
    }

    fn next_flash(&self) -> Option<u64> {
        // Slot zero is the timer. Its completion screen flashes only once.
        self.last_flash
            .filter(|_| self.active_slot() != 0)
            .map(|ms| ms.saturating_add(ALARM_FLASH_MS))
    }

    /// Coalesce missed flashes after a slow refresh or a delayed wake.
    /// This transient state never writes the alarm store.
    pub fn take_alert_frame(&mut self) -> bool {
        if !self.alert() || self.alert_shown() && self.next_flash().is_none_or(|at| self.ms < at) {
            return false;
        }
        self.last_flash = Some(self.ms);
        true
    }

    fn set_delay(&mut self, slot: usize, delay_ms: u64) {
        self.ends[slot] = Some(self.ms.saturating_add(delay_ms));
        let end = self.utc.saturating_add(delay_ms);
        self.state.deadlines[slot] = if valid_time(self.utc) && valid_time(end) {
            end
        } else {
            0
        };
    }

    fn clear(&mut self, slot: usize) {
        self.ends[slot] = None;
        self.state.deadlines[slot] = 0;
    }

    fn finish(&mut self, slot: usize) {
        self.clear(slot);
        self.active.get_or_insert(slot);
        self.state.pending |= 1 << slot;
        if slot == 0 && self.mode == Mode::Countdown {
            self.mode = Mode::Tabs;
        }
    }

    fn active_slot(&self) -> usize {
        self.active
            .unwrap_or_else(|| self.state.pending.trailing_zeros() as usize)
    }

    pub fn answer(&mut self, snooze: bool) {
        let slot = self.active_slot();
        if slot < SLOTS {
            self.last_flash = None;
            self.state.pending &= !(1 << slot);
            self.active = self
                .alert()
                .then(|| self.state.pending.trailing_zeros() as usize);
            if snooze {
                self.set_delay(slot, SNOOZE_MS);
            }
            self.changed = true;
        }
    }

    fn running(&self) -> bool {
        self.ends[0].is_some() || self.state.deadlines[0] != 0
    }

    fn remaining(&self) -> u64 {
        self.ends[0].map_or(self.state.paused_ms, |end| end.saturating_sub(self.ms))
    }

    fn seconds(&self) -> Option<u64> {
        match self.tab {
            Tab::Timer if self.running() => Some(self.remaining().div_ceil(1000)),
            Tab::Stopwatch if self.watch.started.is_some() => Some(self.watch.time(self.ms) / 1000),
            _ => None,
        }
    }

    /// Returns true only for changed readings. No work proportional to the time
    /// spent suspended and no busy polling just to deliver a deadline.
    pub fn tick(&mut self, utc: u64, elapsed: Duration, status: DeviceStatus) -> bool {
        let before = self.state;
        let previous = self.local;
        let seconds = self.seconds();
        let last_minute = self.utc / MINUTE;
        self.utc = utc;
        self.ms = elapsed.as_millis() as u64;
        self.local = status
            .local_day
            .zip(status.minute)
            .filter(|_| valid_time(utc));

        for slot in 0..SLOTS {
            let saved = self.state.deadlines[slot];
            if valid_time(utc) {
                if let Some(end) = self.ends[slot] {
                    // Anchor an offline start after sync. Rebase after a large
                    // time correction without changing the live interval.
                    let corrected = utc.saturating_add(end.saturating_sub(self.ms));
                    if saved.abs_diff(corrected) > 2000 && valid_time(corrected) {
                        self.state.deadlines[slot] = corrected;
                    }
                } else if saved != 0 {
                    self.ends[slot] = Some(self.ms.saturating_add(saved.saturating_sub(utc)));
                }
            }
            if self.ends[slot].is_some_and(|end| end <= self.ms) {
                self.finish(slot);
            }
        }
        if let Some((day, minute)) = self.local {
            for i in 0..self.state.alarms.len() {
                let alarm = self.state.alarms[i];
                let crossed = previous.is_some_and(|(d, m)| {
                    (d, m) < (day, alarm.minute)
                        && alarm.minute <= minute
                        && minute - alarm.minute <= 60
                });
                if alarm.enabled && alarm.last_day != day && (alarm.minute == minute || crossed) {
                    self.state.alarms[i].last_day = day;
                    self.finish(i + 1);
                }
            }
        }
        self.changed |= self.state != before;
        before != self.state
            || previous != self.local
            || last_minute != utc / MINUTE
            || seconds != self.seconds()
    }

    /// Earliest UTC wake. Recheck local time at the hour even if a fullscreen
    /// app hides the clock, so a daylight-saving transition can move an alarm.
    pub fn deadline(&self) -> Option<u64> {
        let countdowns = self
            .ends
            .iter()
            .flatten()
            .copied()
            .chain(self.next_flash())
            .map(|end| self.utc.saturating_add(end.saturating_sub(self.ms)));
        let alarms = self.local.into_iter().flat_map(|(day, minute)| {
            self.state
                .alarms
                .iter()
                .filter(|a| a.enabled)
                .map(move |a| {
                    let tomorrow = a.minute <= minute || a.last_day == day;
                    let minutes =
                        u64::from(a.minute) + 1440 * u64::from(tomorrow) - u64::from(minute);
                    let current = self.utc / MINUTE;
                    (current + minutes).min((current / 60 + 1) * 60) * MINUTE
                })
        });
        countdowns.chain(alarms).min()
    }
}

#[cfg(test)]
#[path = "../../../../tests/apps/clock/lib.rs"]
mod tests;
