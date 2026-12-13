use std::{io, time::Instant};

use esp_idf_sys as sys;
use mintley::os::{
    status::{BatteryReading, DeviceStatus},
    wire,
};

use super::uart::Console;

const MIN_EPOCH_MS: u64 = 946_684_800_000;

pub struct Clock {
    epoch_ms: u64,
    start: Instant,
    pub(crate) offset_minutes: i16,
    simulated_battery: BatteryReading,
}

impl Clock {
    pub fn start(console: &Console) -> io::Result<Self> {
        let (epoch_ms, offset_minutes, simulated_battery) = read_host_epoch(console)?;
        let time = sys::timeval {
            tv_sec: (epoch_ms / 1000) as _,
            tv_usec: ((epoch_ms % 1000) * 1000) as _,
        };
        if unsafe { sys::settimeofday(&time, core::ptr::null()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            epoch_ms,
            start: Instant::now(),
            offset_minutes,
            simulated_battery,
        })
    }

    pub fn now_ms(&self) -> u64 {
        self.epoch_ms
            .saturating_add(self.start.elapsed().as_millis() as u64)
    }

    pub fn status(&self, now_ms: u64, battery: Option<u8>, wifi: bool) -> DeviceStatus {
        DeviceStatus::at(
            now_ms,
            self.offset_minutes,
            battery.or(self.simulated_battery.percent),
            wifi,
        )
    }

    pub fn check_in_battery(&self, physical: BatteryReading) -> BatteryReading {
        if self.simulated_battery.millivolts.is_some() && physical == BatteryReading::default() {
            self.simulated_battery
        } else {
            physical
        }
    }
}

fn read_host_epoch(console: &Console) -> io::Result<(u64, i16, BatteryReading)> {
    println!("{}", wire::CLOCK);
    let mut line = [0; 48];
    let mut count = None::<usize>;
    loop {
        match console.poll()? {
            Some(b'@') => count = Some(0),
            Some(b'\r' | b'\n') => {
                if let Some(len) = count.take()
                    && let Ok(text) = std::str::from_utf8(&line[..len])
                {
                    let mut parts = text.split_ascii_whitespace();
                    if let Some(epoch) = parts
                        .next()
                        .and_then(|value| value.parse::<u64>().ok())
                        .filter(|&value| value >= MIN_EPOCH_MS)
                    {
                        let offset = parts
                            .next()
                            .and_then(|value| value.parse::<i16>().ok())
                            .filter(|value| (-720..=840).contains(value))
                            .unwrap_or_default();
                        let percent = parts
                            .next()
                            .and_then(|value| value.parse::<u8>().ok())
                            .filter(|&value| value <= 100);
                        let millivolts = parts
                            .next()
                            .and_then(|value| value.parse::<u16>().ok())
                            .filter(|value| (2_000..=5_000).contains(value));
                        return Ok((
                            epoch,
                            offset,
                            BatteryReading {
                                percent,
                                millivolts,
                            },
                        ));
                    }
                }
            }
            Some(byte) => {
                count = count.and_then(|len| {
                    *line.get_mut(len)? = byte;
                    Some(len + 1)
                });
            }
            None => {}
        }
    }
}
