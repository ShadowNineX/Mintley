use core::fmt::{self, Display};

use crate::{
    runtime::Event,
    status::DeviceStatus,
    timer::{SESSION_MINUTES, View},
    touch::{Chord, ChordGesture, Gesture, Zone},
};

pub const READY: &str = "MINTLEY READY";
pub const CLOCK: &str = "MINTLEY CLOCK";
pub const EXIT: &str = "MINTLEY EXIT";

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
            Self::Status(status) => write!(
                out,
                "MINTLEY STATUS {} {} {}",
                status.minute.unwrap_or(1440),
                status.battery.unwrap_or(101),
                status.wifi_bars,
            ),
        }
    }
}

pub fn decode_report(line: &str) -> Option<Report> {
    let body = line.trim().strip_prefix("MINTLEY ")?;
    if let Some(fields) = body.strip_prefix("STATUS ") {
        let mut fields = fields.split_ascii_whitespace();
        let minute: u16 = fields.next()?.parse().ok().filter(|&value| value <= 1440)?;
        let battery: u8 = fields.next()?.parse().ok().filter(|&value| value <= 101)?;
        let wifi_bars = fields.next()?.parse().ok().filter(|&value| value <= 3)?;
        if fields.next().is_some() {
            return None;
        }
        return Some(Report::Status(DeviceStatus {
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
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn status_reports_keep_wifi_strength() {
        for (online, rssi, wire) in [
            (false, Some(-55), "MINTLEY STATUS 0 100 0"),
            (true, Some(-90), "MINTLEY STATUS 0 100 1"),
            (true, Some(-72), "MINTLEY STATUS 0 100 2"),
            (true, Some(-51), "MINTLEY STATUS 0 100 3"),
            (true, None, "MINTLEY STATUS 0 100 3"),
        ] {
            let report =
                Report::Status(DeviceStatus::at(0, 0, Some(100), online).with_wifi_rssi(rssi));
            assert_eq!(std::format!("{report}"), wire);
            assert_eq!(decode_report(wire), Some(report));
        }
        assert_eq!(decode_report("MINTLEY STATUS 0 100 0 2"), None);
        assert_eq!(decode_report("MINTLEY STATUS 0 100 4"), None);
    }

    #[test]
    fn serial_input_preserves_all_gestures() {
        for byte in b"123ABCabc<>[](){}s".iter().chain(CHORD_CODES).copied() {
            assert_eq!(decode_event(byte).and_then(encode_event), Some(byte));
        }
        assert_eq!(encode_event(Event::Tick), None);
        assert_eq!(decode_event(b'\n'), None);
    }

    #[test]
    fn chord_codes_preserve_each_combination_and_action() {
        for chord in Chord::ALL {
            for kind in ChordGesture::ALL {
                let event = Event::Touch(Gesture::Chord(chord, kind));
                assert_eq!(decode_event(encode_event(event).unwrap()), Some(event));
            }
        }
        assert_eq!(
            decode_report("MINTLEY CHORD L"),
            Some(Report::Chord(Chord::BothEnds, ChordGesture::Hold))
        );
    }

    #[test]
    fn wide_swipe_codes_preserve_direction_and_span() {
        for (byte, gesture) in [
            (b'(', Gesture::SwipeLeftTwoZones),
            (b')', Gesture::SwipeRightTwoZones),
            (b'{', Gesture::SwipeLeftThreeZones),
            (b'}', Gesture::SwipeRightThreeZones),
        ] {
            let event = Event::Touch(gesture);
            assert_eq!(decode_event(byte), Some(event));
            assert_eq!(encode_event(event), Some(byte));
        }
    }

    #[test]
    fn only_valid_frame_and_power_reports_are_decoded() {
        assert_eq!(
            decode_report("MINTLEY FRAME RUNNING 24\r\n"),
            Some(Report::Frame(View::Running(24)))
        );
        assert_eq!(
            decode_report("MINTLEY POWER ASLEEP"),
            Some(Report::Power { asleep: true })
        );
        assert_eq!(decode_report("MINTLEY FRAME PAUSED 0"), None);
        assert_eq!(decode_report("ESP-IDF v5.5.2"), None);
    }
}
