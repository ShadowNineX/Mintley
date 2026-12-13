//! One time zone for the status bar, Clock and the admin shell.
use crate::drivers::system;
use mintley::os::clock::{stockholm_offset, valid_time};
use std::sync::atomic::{AtomicI16, AtomicU8, Ordering::Relaxed};

const STOCKHOLM: i16 = i16::MIN;
static OFFSET: AtomicI16 = AtomicI16::new(STOCKHOLM);
static SOURCE: AtomicU8 = AtomicU8::new(0);

pub fn set_offset(minutes: i16) {
    OFFSET.store(minutes, Relaxed);
}

pub fn offset(ms: u64) -> i16 {
    let fixed = OFFSET.load(Relaxed);
    if fixed != STOCKHOLM {
        return fixed;
    }
    system::calendar((ms / 1000) as i64).map_or(60, |utc| {
        stockholm_offset(utc.tm_mon + 1, utc.tm_mday, utc.tm_wday, utc.tm_hour)
    })
}

pub fn date(ms: u64, utc: bool) -> Option<String> {
    if !valid_time(ms) {
        return None;
    }
    let minutes = if utc { 0 } else { offset(ms) };
    let t = system::calendar((ms / 1000) as i64 + i64::from(minutes) * 60)?;
    let source = match SOURCE.load(Relaxed) {
        1 => "USB",
        2 => "SNTP",
        _ => "system",
    };
    Some(format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {}{:02}{:02} ({source})",
        t.tm_year + 1900,
        t.tm_mon + 1,
        t.tm_mday,
        t.tm_hour,
        t.tm_min,
        t.tm_sec,
        if minutes < 0 { '-' } else { '+' },
        minutes.unsigned_abs() / 60,
        minutes.unsigned_abs() % 60
    ))
}

#[cfg(feature = "trmnl-x")]
pub use board::*;

#[cfg(feature = "trmnl-x")]
mod board {
    use super::*;
    use crate::{drivers::time_sync, os::Preferences};
    use std::{thread, time::Duration};

    const KEY: &str = "utc_offset";

    #[derive(Default)]
    pub struct Clock {
        task: Option<thread::JoinHandle<bool>>,
        next_attempt: Duration,
        local_minute: Option<(u64, i16)>,
    }

    impl Clock {
        pub fn open() -> Self {
            let zone = Preferences::open("mintley")
                .and_then(|prefs| prefs.key(KEY).get::<u32>())
                .ok()
                .flatten()
                .map(|value| value as i16)
                .filter(|value| (-720..=840).contains(value))
                .unwrap_or(STOCKHOLM);
            set_offset(zone);
            Self::default()
        }

        pub fn offset_minutes(&mut self, ms: u64) -> i16 {
            let minute = ms / 60_000;
            if let Some((cached, minutes)) = self.local_minute
                && minute == cached
            {
                return minutes;
            }
            let minutes = offset(ms);
            self.local_minute = Some((minute, minutes));
            minutes
        }

        /// A network clock never wakes the device or starts either radio.
        pub fn poll(&mut self, elapsed: Duration, online: bool) {
            if let Some(task) = &self.task {
                if !task.is_finished() {
                    return;
                }
                let success = self.task.take().unwrap().join().unwrap_or(false);
                if success {
                    SOURCE.store(2, Relaxed);
                    self.next_attempt = elapsed + Duration::from_secs(6 * 3600);
                }
            }
            if online && elapsed >= self.next_attempt {
                self.next_attempt = elapsed + Duration::from_secs(300);
                self.task = thread::Builder::new()
                    .name("network-time".into())
                    .stack_size(8192)
                    .spawn(time_sync::synchronize)
                    .ok();
            }
        }

        pub fn set_usb(&mut self, line: &str) -> Option<()> {
            let (epoch, zone) = line.split_once(' ')?;
            let ms = epoch.parse::<u64>().ok().filter(|v| valid_time(*v))?;
            let minutes = match zone {
                "Europe/Stockholm" => STOCKHOLM,
                _ => zone
                    .parse::<i16>()
                    .ok()
                    .filter(|v| (-720..=840).contains(v))?,
            };
            system::set_time(ms).ok()?;
            set_offset(minutes);
            SOURCE.store(1, Relaxed);
            self.local_minute = None;
            if Preferences::open("mintley")
                .and_then(|prefs| prefs.key(KEY).set(minutes as u32))
                .is_err()
            {
                eprintln!("UTC offset changed until restart only");
            }
            Some(())
        }
    }
}
