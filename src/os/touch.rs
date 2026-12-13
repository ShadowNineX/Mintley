mod chord;

use chord::Target;
pub use chord::{Chord, ChordGesture};

const DOUBLE_TAP_MS: u64 = 300;
const FLICK_MS: u64 = 250;
const HOLD_MS: u64 = 600;
/// Maximum time for additional contacts to join a press as a chord.
pub const CHORD_JOIN_MS: u64 = 80;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Zone {
    Left,
    Center,
    Right,
}

impl Zone {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub fn at(x: u32, width: u32) -> Option<Self> {
        if x >= width {
            return None;
        }
        Some(Self::ALL[(u64::from(x) * 3 / u64::from(width)) as usize])
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gesture {
    Tap(Zone),
    DoubleTap(Zone),
    Hold(Zone),
    Chord(Chord, ChordGesture),
    SwipeLeft,
    SwipeRight,
    SwipeLeftTwoZones,
    SwipeRightTwoZones,
    SwipeLeftThreeZones,
    SwipeRightThreeZones,
    FlickLeft,
    FlickRight,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Contact {
    At(u32),
    Chord(Chord),
    Up,
    Cancel,
}

struct Press {
    x: u32,
    zone: Zone,
    started_ms: u64,
    motion: Option<Motion>,
    reported: bool,
}

impl Press {
    fn track_motion(&mut self, x: u32, threshold: u32) {
        match &mut self.motion {
            Some(motion) => {
                motion.extreme = if motion.right {
                    motion.extreme.max(x)
                } else {
                    motion.extreme.min(x)
                };
            }
            None if x.abs_diff(self.x) >= threshold => {
                self.motion = Some(Motion {
                    right: x > self.x,
                    extreme: x,
                });
            }
            None => (),
        }
    }
}

#[derive(Clone, Copy)]
struct Motion {
    right: bool,
    extreme: u32,
}

impl Motion {
    fn gesture(self, start: Zone, width: u32, duration: u64) -> Gesture {
        let end = Zone::at(self.extreme, width).expect("motion stays within the touchbar");
        let crossed = (start as u8).abs_diff(end as u8);
        match (self.right, crossed, duration < FLICK_MS) {
            (false, 0, true) => Gesture::FlickLeft,
            (true, 0, true) => Gesture::FlickRight,
            (false, 0, false) => Gesture::SwipeLeft,
            (true, 0, false) => Gesture::SwipeRight,
            (false, 1, _) => Gesture::SwipeLeftTwoZones,
            (true, 1, _) => Gesture::SwipeRightTwoZones,
            (false, _, _) => Gesture::SwipeLeftThreeZones,
            (true, _, _) => Gesture::SwipeRightThreeZones,
        }
    }
}

struct ChordPress {
    zones: Chord,
    began_at: u64,
    complete_at: u64,
    released_at: Option<u64>,
    reported: bool,
}

pub struct GestureRecognizer {
    width: u32,
    press: Option<Press>,
    tap: Option<(Target, u64)>,
    chord: Option<ChordPress>,
}

impl GestureRecognizer {
    pub fn new(width: u32) -> Self {
        Self {
            width,
            press: None,
            tap: None,
            chord: None,
        }
    }

    pub fn cancel(&mut self) {
        self.press = None;
        self.chord = None;
        self.tap = None;
    }

    /// Menus give each side tap its own step. Only consume a completed
    /// release. Consume center taps immediately on the keyboard so they can
    /// never linger and activate a menu after the keyboard has closed.
    pub fn take_step(&mut self, typing: bool) -> Option<Gesture> {
        match self.tap {
            Some((Target::Zone(Zone::Center), _)) if typing => self.take_tap(),
            Some((Target::Zone(Zone::Left | Zone::Right), _)) => self.take_tap(),
            _ => None,
        }
    }

    /// Sample the touchbar using a monotonic clock. A later gesture may resolve a pending tap.
    /// Motion is reported on release so its zone span can grow during the contact.
    pub fn sample(&mut self, now_ms: u64, contact: Contact) -> [Option<Gesture>; 2] {
        let mut earlier = None;
        if self.chord.is_some() || matches!(contact, Contact::Chord(_)) {
            return self.sample_chord(now_ms, contact);
        }
        if self.press.is_none() {
            if self.tap.is_some_and(|(_, until)| now_ms >= until) {
                earlier = self.take_tap();
            }
            if let Contact::At(x) = contact
                && let Some(zone) = Zone::at(x, self.width)
            {
                if self.tap.is_some_and(|(first, _)| match first {
                    Target::Zone(first) => first != zone,
                    // A provisional slider coordinate can land between the
                    // fingers of a chord, outside the actual touched zones.
                    Target::Chord(_) => false,
                }) {
                    earlier = self.take_tap();
                }
                self.press = Some(Press {
                    x,
                    zone,
                    started_ms: now_ms,
                    motion: None,
                    reported: false,
                });
            }
            return [earlier, None];
        }

        let press = self.press.as_mut().unwrap();
        let duration = now_ms.saturating_sub(press.started_ms);
        let result = match contact {
            Contact::At(x) if x < self.width && !press.reported => {
                press.track_motion(x, (self.width / 8).max(1));
                if press.motion.is_none() && duration >= HOLD_MS {
                    press.reported = true;
                    let zone = press.zone;
                    earlier = self.take_tap();
                    Some(Gesture::Hold(zone))
                } else {
                    None
                }
            }
            Contact::At(_) | Contact::Chord(_) => None,
            Contact::Cancel => {
                self.press = None;
                earlier = self.take_tap();
                None
            }
            Contact::Up => {
                let zone = press.zone;
                let reported = press.reported;
                let motion = press.motion;
                self.press = None;
                if reported {
                    None
                } else if let Some(motion) = motion {
                    earlier = self.take_tap();
                    Some(motion.gesture(zone, self.width, duration))
                } else if duration >= HOLD_MS {
                    earlier = self.take_tap();
                    Some(Gesture::Hold(zone))
                } else {
                    return self.finish_tap(Target::Zone(zone), now_ms);
                }
            }
        };
        [earlier, result]
    }

    fn sample_chord(&mut self, now_ms: u64, contact: Contact) -> [Option<Gesture>; 2] {
        let single = self.press.take();
        let Some(mut press) = self.chord.take() else {
            let Contact::Chord(zones) = contact else {
                unreachable!()
            };
            let earlier = if self.tap.is_some_and(|(first, until)| {
                single.as_ref().map_or(now_ms, |press| press.started_ms) >= until
                    || !matches!(first, Target::Chord(first) if first.includes(zones))
            }) {
                self.take_tap()
            } else {
                None
            };
            self.chord = Some(ChordPress {
                zones,
                began_at: now_ms,
                complete_at: now_ms,
                released_at: None,
                reported: single.is_some_and(|press| press.reported),
            });
            return [earlier, None];
        };

        match contact {
            Contact::Cancel => return [self.take_tap(), None],
            Contact::Up if press.reported => return [None, None],
            Contact::Up => {
                let duration = press
                    .released_at
                    .unwrap_or(now_ms)
                    .saturating_sub(press.complete_at);
                if duration >= HOLD_MS {
                    return [
                        self.take_tap(),
                        Some(Gesture::Chord(press.zones, ChordGesture::Hold)),
                    ];
                }
                return self.finish_tap(Target::Chord(press.zones), now_ms);
            }
            Contact::Chord(zones)
                if zones.includes(press.zones)
                    && zones != press.zones
                    && press.released_at.is_none()
                    && now_ms.saturating_sub(press.began_at) <= CHORD_JOIN_MS =>
            {
                press.zones = zones;
                press.complete_at = now_ms;
            }
            Contact::Chord(zones) if zones.includes(press.zones) => {}
            Contact::At(_) | Contact::Chord(_) => {
                press.released_at.get_or_insert(now_ms);
            }
        }
        let result = if !press.reported
            && press.released_at.is_none()
            && now_ms.saturating_sub(press.complete_at) >= HOLD_MS
        {
            press.reported = true;
            [
                self.take_tap(),
                Some(Gesture::Chord(press.zones, ChordGesture::Hold)),
            ]
        } else {
            [None, None]
        };
        self.chord = Some(press);
        result
    }

    fn finish_tap(&mut self, target: Target, now_ms: u64) -> [Option<Gesture>; 2] {
        if self.tap.is_some_and(|(first, _)| first == target) {
            self.tap = None;
            return [None, Some(target.double_tap())];
        }
        let earlier = self.take_tap();
        self.tap = Some((target, now_ms.saturating_add(DOUBLE_TAP_MS)));
        [earlier, None]
    }

    fn take_tap(&mut self) -> Option<Gesture> {
        self.tap.take().map(|(target, _)| target.tap())
    }
}

#[cfg(test)]
#[path = "../../tests/os/core/touch.rs"]
mod tests;
