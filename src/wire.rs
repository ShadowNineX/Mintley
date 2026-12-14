//! Product protocol used by the desktop and emulator firmware.
use core::fmt::{self, Display};

use crate::os::{
    clock,
    resources::{Capacity, Resources},
    runtime::Event,
    status::DeviceStatus,
    timer::{SESSION_MINUTES, View},
    touch::{Chord, ChordGesture, Gesture, Zone},
};

pub const READY: &str = "MINTLEY READY";
pub const CLOCK: &str = "MINTLEY CLOCK";
pub const EXIT: &str = "MINTLEY EXIT";

pub use mintley_api::native::radio::Radio;

const CHORD_CODES: &[u8; 12] = b"DEFGHIJKLMNO";

fn decode_chord(byte: u8) -> Option<(Chord, ChordGesture)> {
    let index = CHORD_CODES.iter().position(|&code| code == byte)?;
    Some((Chord::ALL[index / 3], ChordGesture::ALL[index % 3]))
}

fn encode_chord(chord: Chord, kind: ChordGesture) -> u8 {
    let index = Chord::ALL.iter().position(|&zones| zones == chord).unwrap();
    CHORD_CODES[index * 3 + kind as usize]
}

pub fn decode_event(byte: u8) -> Option<Event> {
    let gesture = match byte {
        b'1'..=b'3' => Gesture::Tap(Zone::ALL[usize::from(byte - b'1')]),
        b'A'..=b'C' => Gesture::DoubleTap(Zone::ALL[usize::from(byte - b'A')]),
        b'a'..=b'c' => Gesture::Hold(Zone::ALL[usize::from(byte - b'a')]),
        b'<' => Gesture::SwipeLeft,
        b'>' => Gesture::SwipeRight,
        b'(' => Gesture::SwipeLeftTwoZones,
        b')' => Gesture::SwipeRightTwoZones,
        b'{' => Gesture::SwipeLeftThreeZones,
        b'}' => Gesture::SwipeRightThreeZones,
        b'[' => Gesture::FlickLeft,
        b']' => Gesture::FlickRight,
        b's' => return Some(Event::ToggleSleep),
        _ => {
            let (chord, kind) = decode_chord(byte)?;
            Gesture::Chord(chord, kind)
        }
    };
    Some(Event::Touch(gesture))
}

pub fn encode_event(event: Event) -> Option<u8> {
    let value = match event {
        Event::Tick => return None,
        Event::ToggleSleep => b's',
        Event::Touch(Gesture::Tap(zone)) => b'1' + zone as u8,
        Event::Touch(Gesture::DoubleTap(zone)) => b'A' + zone as u8,
        Event::Touch(Gesture::Hold(zone)) => b'a' + zone as u8,
        Event::Touch(Gesture::Chord(chord, kind)) => encode_chord(chord, kind),
        Event::Touch(Gesture::SwipeLeft) => b'<',
        Event::Touch(Gesture::SwipeRight) => b'>',
        Event::Touch(Gesture::SwipeLeftTwoZones) => b'(',
        Event::Touch(Gesture::SwipeRightTwoZones) => b')',
        Event::Touch(Gesture::SwipeLeftThreeZones) => b'{',
        Event::Touch(Gesture::SwipeRightThreeZones) => b'}',
        Event::Touch(Gesture::FlickLeft) => b'[',
        Event::Touch(Gesture::FlickRight) => b']',
    };
    Some(value)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Report {
    Frame(View),
    Power { asleep: bool },
    Chord(Chord, ChordGesture),
    Status(DeviceStatus),
    Resources(Resources),
    NavigationHidden(bool),
}

impl Display for Report {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame(View::Ready) => out.write_str("MINTLEY FRAME READY"),
            Self::Frame(View::Finished) => out.write_str("MINTLEY FRAME COMPLETE"),
            Self::Frame(View::Running(minutes)) => write!(out, "MINTLEY FRAME RUNNING {minutes}"),
            Self::Frame(View::Paused(minutes)) => write!(out, "MINTLEY FRAME PAUSED {minutes}"),
            Self::Power { asleep: true } => out.write_str("MINTLEY POWER ASLEEP"),
            Self::Power { asleep: false } => out.write_str("MINTLEY POWER AWAKE"),
            Self::Chord(chord, kind) => write!(
                out,
                "MINTLEY CHORD {}",
                char::from(encode_chord(*chord, *kind))
            ),
            Self::NavigationHidden(hidden) => write!(out, "MINTLEY HIDE-NAV {}", u8::from(*hidden)),
            Self::Resources(stats) => write!(
                out,
                "MINTLEY RESOURCES {} {} {} {} {} {}",
                stats.ram.free,
                stats.ram.total,
                stats.psram.free,
                stats.psram.total,
                stats.storage.free,
                stats.storage.total
            ),
            Self::Status(status) => {
                write!(
                    out,
                    "MINTLEY STATUS {} {} {}",
                    status.minute.unwrap_or(1440),
                    status.battery.unwrap_or(101),
                    status.wifi_bars
                )?;
                if let Some(day) = status.local_day {
                    write!(out, " day={day}")?;
                }
                Ok(())
            }
        }
    }
}

pub fn decode_report(line: &str) -> Option<Report> {
    let body = line.trim().strip_prefix("MINTLEY ")?;
    if let Some(fields) = body.strip_prefix("RESOURCES ") {
        let mut fields = fields.split_ascii_whitespace();
        let mut capacity = || {
            let free = fields.next()?.parse().ok()?;
            let total = fields.next()?.parse().ok()?;
            (free <= total).then_some(Capacity { free, total })
        };
        let stats = Resources {
            ram: capacity()?,
            psram: capacity()?,
            storage: capacity()?,
        };
        return fields.next().is_none().then_some(Report::Resources(stats));
    }
    if let Some(fields) = body.strip_prefix("STATUS ") {
        let mut fields = fields.split_ascii_whitespace();
        let minute: u16 = fields.next()?.parse().ok().filter(|&value| value <= 1440)?;
        let battery: u8 = fields.next()?.parse().ok().filter(|&value| value <= 101)?;
        let wifi_bars = fields
            .next()?
            .parse()
            .ok()
            .filter(|value| (-1..=3).contains(value))?;
        let local_day = match fields.next() {
            None => None,
            Some(day) => Some(
                day.strip_prefix("day=")?
                    .parse::<u32>()
                    .ok()
                    .filter(|&day| clock::week(day).is_some() && minute < 1440)?,
            ),
        };
        if fields.next().is_some() {
            return None;
        }
        return Some(Report::Status(DeviceStatus {
            local_day,
            minute: (minute < 1440).then_some(minute),
            battery: (battery <= 100).then_some(battery),
            wifi_bars,
        }));
    }
    if let Some([byte]) = body.strip_prefix("CHORD ").map(str::as_bytes) {
        let (chord, kind) = decode_chord(*byte)?;
        return Some(Report::Chord(chord, kind));
    }
    match body {
        "HIDE-NAV 0" => return Some(Report::NavigationHidden(false)),
        "HIDE-NAV 1" => return Some(Report::NavigationHidden(true)),
        "POWER ASLEEP" => return Some(Report::Power { asleep: true }),
        "POWER AWAKE" => return Some(Report::Power { asleep: false }),
        "FRAME READY" => return Some(Report::Frame(View::Ready)),
        "FRAME COMPLETE" => return Some(Report::Frame(View::Finished)),
        _ => {}
    }
    let (kind, minutes) = body.rsplit_once(' ')?;
    let minutes = minutes
        .parse::<u8>()
        .ok()
        .filter(|minutes| (1..=SESSION_MINUTES).contains(minutes))?;
    let view = match kind {
        "FRAME RUNNING" => View::Running(minutes),
        "FRAME PAUSED" => View::Paused(minutes),
        _ => return None,
    };
    Some(Report::Frame(view))
}

#[cfg(test)]
#[path = "../tests/wire/mod.rs"]
mod tests;
