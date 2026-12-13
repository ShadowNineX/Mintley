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
mod tests {
    use super::*;

    #[test]
    fn maps_zone_boundaries_and_rejects_outside() {
        let panel_width = 1872;
        for (x, expected) in [
            (0, Some(Zone::Left)),
            (623, Some(Zone::Left)),
            (624, Some(Zone::Center)),
            (1247, Some(Zone::Center)),
            (1248, Some(Zone::Right)),
            (1871, Some(Zone::Right)),
            (1872, None),
        ] {
            assert_eq!(Zone::at(x, panel_width), expected);
        }
        assert_eq!(Zone::at(0, 0), None);
    }

    #[test]
    fn separates_single_double_and_cross_zone_taps() {
        let mut gestures = GestureRecognizer::new(300);
        assert_eq!(gestures.sample(0, Contact::At(150)), [None, None]);
        assert_eq!(gestures.sample(20, Contact::Up), [None, None]);
        assert_eq!(gestures.sample(319, Contact::Up), [None, None]);
        assert_eq!(
            gestures.sample(320, Contact::Up),
            [Some(Gesture::Tap(Zone::Center)), None]
        );

        gestures.sample(400, Contact::At(150));
        gestures.sample(420, Contact::Up);
        gestures.sample(480, Contact::At(150));
        assert_eq!(
            gestures.sample(500, Contact::Up),
            [None, Some(Gesture::DoubleTap(Zone::Center))]
        );
        assert_eq!(gestures.sample(810, Contact::Up), [None, None]);

        gestures.sample(900, Contact::At(150));
        gestures.sample(920, Contact::Up);
        assert_eq!(
            gestures.sample(980, Contact::At(250)),
            [Some(Gesture::Tap(Zone::Center)), None]
        );
        gestures.sample(1_000, Contact::Up);
        assert_eq!(
            gestures.sample(1_300, Contact::Up),
            [Some(Gesture::Tap(Zone::Right)), None]
        );
    }

    #[test]
    fn holds_and_swipes_fire_once_and_cancel_discards_contact() {
        let mut gestures = GestureRecognizer::new(300);
        gestures.sample(0, Contact::At(150));
        assert_eq!(
            gestures.sample(600, Contact::At(151)),
            [None, Some(Gesture::Hold(Zone::Center))]
        );
        assert_eq!(gestures.sample(800, Contact::Up), [None, None]);

        gestures.sample(900, Contact::At(150));
        assert_eq!(gestures.sample(950, Contact::At(195)), [None, None]);
        assert_eq!(
            gestures.sample(980, Contact::Up),
            [None, Some(Gesture::FlickRight)]
        );

        gestures.sample(1_000, Contact::At(185));
        assert_eq!(gestures.sample(1_250, Contact::At(140)), [None, None]);
        assert_eq!(gestures.sample(1_260, Contact::At(144)), [None, None]);
        assert_eq!(
            gestures.sample(1_280, Contact::Up),
            [None, Some(Gesture::SwipeLeft)]
        );
        assert_eq!(gestures.sample(1_290, Contact::Up), [None, None]);
        gestures.sample(1_300, Contact::At(10));
        gestures.sample(1_310, Contact::Cancel);
        assert_eq!(gestures.sample(1_700, Contact::Up), [None, None]);
    }

    #[test]
    fn swipes_use_the_furthest_zone_in_the_initial_direction_on_release() {
        for (positions, expected) in [
            ([40, 85, 110, 95], Gesture::SwipeRightTwoZones),
            ([260, 215, 185, 205], Gesture::SwipeLeftTwoZones),
            ([40, 140, 215, 195], Gesture::SwipeRightThreeZones),
            ([260, 155, 85, 105], Gesture::SwipeLeftThreeZones),
        ] {
            let mut gestures = GestureRecognizer::new(300);
            for (at, x) in [0, 250, 450, 550].into_iter().zip(positions) {
                assert_eq!(gestures.sample(at, Contact::At(x)), [None, None]);
            }
            assert_eq!(gestures.sample(600, Contact::Up), [None, Some(expected)]);
            assert_eq!(gestures.sample(900, Contact::Up), [None, None]);
        }
    }

    #[test]
    fn cancel_discards_a_swipe_that_has_crossed_all_zones() {
        let mut gestures = GestureRecognizer::new(300);
        assert_eq!(gestures.sample(0, Contact::At(15)), [None, None]);
        assert_eq!(gestures.sample(260, Contact::At(145)), [None, None]);
        assert_eq!(gestures.sample(340, Contact::At(270)), [None, None]);
        assert_eq!(gestures.sample(400, Contact::Cancel), [None, None]);
        assert_eq!(gestures.sample(500, Contact::Up), [None, None]);
        assert_eq!(gestures.sample(850, Contact::Up), [None, None]);
    }

    #[test]
    fn quick_cross_zone_motion_keeps_its_swipe_width() {
        for (start, end, expected) in [
            (40, 145, Gesture::SwipeRightTwoZones),
            (260, 145, Gesture::SwipeLeftTwoZones),
            (40, 260, Gesture::SwipeRightThreeZones),
            (260, 40, Gesture::SwipeLeftThreeZones),
        ] {
            let mut gestures = GestureRecognizer::new(300);
            assert_eq!(gestures.sample(0, Contact::At(start)), [None, None]);
            assert_eq!(gestures.sample(40, Contact::At(end)), [None, None]);
            assert_eq!(gestures.sample(70, Contact::Up), [None, Some(expected)]);
        }
    }

    #[test]
    fn all_chords_recognize_tap_double_tap_and_hold() {
        for chord in Chord::ALL {
            let mut gestures = GestureRecognizer::new(300);
            let down = Contact::Chord(chord);
            assert_eq!(gestures.sample(0, down), [None, None]);
            assert_eq!(gestures.sample(50, Contact::Up), [None, None]);
            assert_eq!(gestures.sample(349, Contact::Up), [None, None]);
            assert_eq!(
                gestures.sample(350, Contact::Up),
                [Some(Gesture::Chord(chord, ChordGesture::Tap)), None]
            );
            gestures.sample(400, down);
            gestures.sample(450, Contact::Up);
            gestures.sample(500, down);
            assert_eq!(
                gestures.sample(550, Contact::Up),
                [None, Some(Gesture::Chord(chord, ChordGesture::DoubleTap))]
            );
            gestures.sample(600, down);
            assert_eq!(gestures.sample(1199, down), [None, None]);
            assert_eq!(
                gestures.sample(1200, down),
                [None, Some(Gesture::Chord(chord, ChordGesture::Hold))]
            );
            assert_eq!(gestures.sample(1250, down), [None, None]);
            assert_eq!(gestures.sample(1300, Contact::Up), [None, None]);
            assert_eq!(gestures.sample(1600, Contact::Up), [None, None]);
        }
    }

    #[test]
    fn staggered_three_zone_press_survives_partial_release_without_single_taps() {
        let mut gestures = GestureRecognizer::new(300);
        gestures.sample(0, Contact::At(10));
        gestures.sample(10, Contact::Chord(Chord::LeftCenter));
        gestures.sample(40, Contact::Chord(Chord::All));
        gestures.sample(100, Contact::Chord(Chord::CenterRight));
        gestures.sample(150, Contact::At(250));
        assert_eq!(gestures.sample(800, Contact::Up), [None, None]);
        assert_eq!(
            gestures.sample(1100, Contact::Up),
            [Some(Gesture::Chord(Chord::All, ChordGesture::Tap)), None]
        );
    }

    #[test]
    fn changing_chords_does_not_count_as_a_double_tap() {
        let mut gestures = GestureRecognizer::new(300);
        gestures.sample(0, Contact::Chord(Chord::LeftCenter));
        gestures.sample(50, Contact::Up);
        assert_eq!(
            gestures.sample(100, Contact::Chord(Chord::CenterRight)),
            [
                Some(Gesture::Chord(Chord::LeftCenter, ChordGesture::Tap)),
                None
            ]
        );
        assert_eq!(gestures.sample(150, Contact::Up), [None, None]);
        assert_eq!(
            gestures.sample(450, Contact::Up),
            [
                Some(Gesture::Chord(Chord::CenterRight, ChordGesture::Tap)),
                None
            ]
        );
    }
}
