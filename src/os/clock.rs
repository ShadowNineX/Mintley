//! Time zone policy shared by the device status bar, apps and shell.
//! System timestamps and all playlist deadlines are always UTC.
pub const MIN_EPOCH_MS: u64 = 946_684_800_000;
pub const MAX_EPOCH_MS: u64 = 4_102_444_800_000;

pub fn valid_time(ms: u64) -> bool {
    (MIN_EPOCH_MS..MAX_EPOCH_MS).contains(&ms)
}

/// Swedish summer time starts and ends at 01:00 UTC on the last Sundays
/// in March and October. Month and day are one-based, Sunday is weekday 0.
pub fn stockholm_offset(month: i32, day: i32, weekday: i32, hour: i32) -> i16 {
    let after_transition = day - weekday >= 25 && (weekday != 0 || hour >= 1);
    let summer = match month {
        3 => after_transition,
        4..=9 => true,
        10 => !after_transition,
        _ => false,
    };
    if summer { 120 } else { 60 }
}

#[cfg(test)]
#[path = "../../tests/os/core/clock.rs"]
mod tests;
