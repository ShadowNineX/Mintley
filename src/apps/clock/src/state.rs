//! Only durable choices and deadlines belong here. No per-second flash writes.
use mintley_api::native::{clock::valid_time, preferences::Record};

use super::{CITIES, SLOTS};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Alarm {
    pub minute: u16,
    pub enabled: bool,
    pub last_day: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    pub(super) city: usize,
    pub(super) alarms: [Alarm; 3],
    pub(super) timer_seconds: u32,
    pub(super) paused_ms: u64,
    // Slot zero is the timer. The other slots hold snoozed alarms.
    pub(super) deadlines: [u64; SLOTS],
    pub(super) pending: u8,
}

impl Default for State {
    fn default() -> Self {
        Self {
            city: 0,
            alarms: [420, 480, 540].map(|minute| Alarm {
                minute,
                ..Alarm::default()
            }),
            timer_seconds: 300,
            paused_ms: 0,
            deadlines: [0; SLOTS],
            pending: 0,
        }
    }
}

impl State {
    pub fn encode_text(&self) -> String {
        use std::fmt::Write;
        let mut out = format!(
            "1,{},{},{},{}",
            self.city, self.timer_seconds, self.paused_ms, self.pending
        );
        for alarm in self.alarms {
            write!(
                out,
                ",{},{},{}",
                alarm.minute,
                u8::from(alarm.enabled),
                alarm.last_day
            )
            .unwrap();
        }
        for ms in self.deadlines {
            write!(out, ",{ms}").unwrap();
        }
        out
    }

    pub fn parse(text: &str) -> Option<Self> {
        if text.len() > Self::MAX_BYTES {
            return None;
        }
        let mut fields = text.split(',');
        if fields.next()? != "1" {
            return None;
        }
        let mut state = Self {
            city: fields.next()?.parse().ok()?,
            timer_seconds: fields.next()?.parse().ok()?,
            paused_ms: fields.next()?.parse().ok()?,
            pending: fields.next()?.parse().ok()?,
            ..Self::default()
        };
        if state.city >= CITIES.len()
            || !(1..86400).contains(&state.timer_seconds)
            || state.paused_ms > 86_399_000
            || state.pending >= 1 << SLOTS
        {
            return None;
        }
        for alarm in &mut state.alarms {
            alarm.minute = fields.next()?.parse().ok()?;
            alarm.enabled = match fields.next()? {
                "0" => false,
                "1" => true,
                _ => return None,
            };
            alarm.last_day = fields.next()?.parse().ok()?;
            if alarm.minute >= 1440 || alarm.last_day > 47_482 {
                return None;
            }
        }
        for (i, ms) in state.deadlines.iter_mut().enumerate() {
            *ms = fields.next()?.parse().ok()?;
            if *ms != 0 && (!valid_time(*ms) || state.pending & (1 << i) != 0) {
                return None;
            }
        }
        if state.paused_ms != 0 && (state.deadlines[0] != 0 || state.pending & 1 != 0) {
            return None;
        }
        (state.encode_text() == text).then_some(state)
    }
}

impl Record for State {
    const MAX_BYTES: usize = 128;

    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(self.encode_text().as_bytes());
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        Self::parse(core::str::from_utf8(bytes).ok()?)
    }
}
