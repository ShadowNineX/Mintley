//! Shared clock and calendar contracts.
use alloc::{format, string::String};

/// A rendered clock tool or alert, owned by the caller.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct View {
    pub tab: usize,
    pub alert: bool,
    pub title: String,
    pub digits: String,
    pub field: Option<usize>,
    pub detail: String,
    pub rows: [(String, String); 3],
    pub controls: [&'static str; 3],
}

pub const MIN_EPOCH_MS: u64 = 946_684_800_000;
pub const MAX_EPOCH_MS: u64 = 4_102_444_800_000;

pub fn valid_time(ms: u64) -> bool {
    (MIN_EPOCH_MS..MAX_EPOCH_MS).contains(&ms)
}

/// Presentation only. Alarm schedules and UTC deadlines never change format.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TimeFormat {
    pub twelve_hour: bool,
}

impl TimeFormat {
    pub fn format(self, minute: u16) -> String {
        let hour = minute / 60;
        let minutes = minute % 60;
        if self.twelve_hour {
            let period = if hour < 12 { "AM" } else { "PM" };
            let hour = (hour + 11) % 12 + 1;
            format!("{hour:02}:{minutes:02} {period}")
        } else {
            format!("{hour:02}:{minutes:02}")
        }
    }
}

/// Calendar data for a Monday-first week. Input has already been adjusted
/// to the device's time zone, so DST does not shift adjacent days.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Week {
    pub month: &'static str,
    pub weekday: usize,
    pub days: [u8; 7],
}

pub fn week(day: u32) -> Option<Week> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    // Include the adjacent local day at either end of the valid UTC interval.
    if !(10_956..=47_482).contains(&day) {
        return None;
    }
    let weekday = (day as usize + 3) % 7; // 1970-01-01 was a Thursday.
    let mut remaining = day - weekday as u32;
    let mut year = 1970u32;
    let leap = |y: u32| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    while remaining >= 365 + u32::from(leap(year)) {
        remaining -= 365 + u32::from(leap(year));
        year += 1;
    }
    let mut days = [0; 7];
    let mut month = 0;
    let mut today = 0;
    for (index, date) in days.iter_mut().enumerate() {
        loop {
            let length = match month {
                1 => 28 + u32::from(leap(year)),
                3 | 5 | 8 | 10 => 30,
                _ => 31,
            };
            if remaining < length {
                break;
            }
            remaining -= length;
            month += 1;
            if month == 12 {
                month = 0;
                year += 1;
            }
        }
        if index == weekday {
            today = month;
        }
        *date = remaining as u8 + 1;
        remaining += 1;
    }
    Some(Week {
        month: MONTHS[today],
        weekday,
        days,
    })
}
