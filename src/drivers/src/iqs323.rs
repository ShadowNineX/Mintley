//! Decode the TRMNL X IQS323 register snapshot before classifying gestures.

use mintley_core::touch::{CHORD_JOIN_MS, Chord, Contact};

/// System Status, Gesture Status, and Slider Position, read together from 0x10.
pub const SNAPSHOT_LEN: usize = 6;
const SLIDER_MAX: u32 = 2048;
pub const SLIDER_WIDTH: u32 = SLIDER_MAX + 1;
const CHORD_SETTLE_MS: u64 = 32;
pub const STATUS_ATI_ACTIVE: u8 = 1 << 5;
pub const STATUS_ATI_ERROR: u8 = 1 << 6;
pub const STATUS_RESET: u8 = 1 << 7;
pub const STATUS_UNRELIABLE: u8 = STATUS_RESET | STATUS_ATI_ERROR | STATUS_ATI_ACTIVE;

/// Touch flags alternate with proximity in the high byte of System Status.
pub fn touch_mask(channels: u8) -> u8 {
    ((channels & 0x02) >> 1) | ((channels & 0x08) >> 2) | ((channels & 0x20) >> 3)
}

struct Touch {
    started_at: u64,
    origin: u32,
    moved: bool,
    candidate: Option<(Chord, u64, u32)>,
    chord: bool,
}

#[derive(Default)]
pub struct Iqs323 {
    touch: Option<Touch>,
}

impl Iqs323 {
    /// Convert one register snapshot into the OS touch input format.
    pub fn contact(&mut self, now_ms: u64, snapshot: [u8; SNAPSHOT_LEN]) -> Contact {
        if snapshot[0] & STATUS_UNRELIABLE != 0 {
            self.touch = None;
            return Contact::Cancel;
        }
        self.contact_at(now_ms, snapshot)
    }

    fn contact_at(
        &mut self,
        now_ms: u64,
        [_, channels, _, _, low, high]: [u8; SNAPSHOT_LEN],
    ) -> Contact {
        let mask = touch_mask(channels);
        if mask == 0 {
            self.touch = None;
            return Contact::Up;
        }
        let position = u32::from(u16::from_le_bytes([low, high]));
        let position = if position <= SLIDER_MAX {
            position
        } else {
            // A channel still provides a tap position when the slider has no coordinate.
            (2 * mask.trailing_zeros() + 1) * SLIDER_WIDTH / 6
        };
        let touch = self.touch.get_or_insert(Touch {
            started_at: now_ms,
            origin: position,
            moved: false,
            candidate: None,
            chord: false,
        });
        let chord = Chord::from_mask(mask);
        if touch.chord {
            return chord.map_or(Contact::At(position), Contact::Chord);
        }
        if let Some(chord) = chord
            && !touch.moved
        {
            let (_, since, anchor) = match touch.candidate {
                Some(candidate) if candidate.0 == chord => candidate,
                _ if now_ms.saturating_sub(touch.started_at) <= CHORD_JOIN_MS => {
                    let candidate = (chord, now_ms, position);
                    touch.candidate = Some(candidate);
                    candidate
                }
                _ => return Contact::At(position),
            };
            if anchor.abs_diff(position) >= SLIDER_WIDTH / 16 {
                touch.moved = true;
            } else if now_ms.saturating_sub(since) >= CHORD_SETTLE_MS {
                touch.chord = true;
                return Contact::Chord(chord);
            }
        } else {
            touch.candidate = None;
            touch.moved |= position.abs_diff(touch.origin) >= SLIDER_WIDTH / 8;
        }
        Contact::At(position)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mintley_core::touch::{ChordGesture, Gesture, GestureRecognizer};

    struct Touchbar(Iqs323, GestureRecognizer);

    impl Touchbar {
        fn new() -> Self {
            Self(Iqs323::default(), GestureRecognizer::new(SLIDER_WIDTH))
        }

        fn sample(&mut self, now_ms: u64, snapshot: [u8; SNAPSHOT_LEN]) -> [Option<Gesture>; 2] {
            match self.0.contact(now_ms, snapshot) {
                Contact::Cancel => {
                    self.1.cancel();
                    [None, None]
                }
                contact => self.1.sample(now_ms, contact),
            }
        }
    }

    fn sample(mask: u8, position: u16) -> [u8; SNAPSHOT_LEN] {
        let flags = ((mask & 1) << 1) | ((mask & 2) << 2) | ((mask & 4) << 3);
        let [lo, hi] = position.to_le_bytes();
        [0, flags, 0, 0, lo, hi]
    }

    #[test]
    fn decodes_every_combination_with_staggered_press_and_release() {
        for chord in Chord::ALL {
            let mut input = Touchbar::new();
            let mask = chord as u8;
            let first = 1 << mask.trailing_zeros();
            input.sample(0, sample(first, 400));
            input.sample(16, sample(mask, 900));
            input.sample(48, sample(mask, 900));
            input.sample(64, sample(first, 900));
            input.sample(80, sample(0, 0));
            assert_eq!(
                input.sample(380, sample(0, 0)),
                [Some(Gesture::Chord(chord, ChordGesture::Tap)), None]
            );
        }
    }

    #[test]
    fn both_ends_double_tap_ignores_the_midpoint_coordinate() {
        let mut input = Touchbar::new();
        let mask = Chord::BothEnds as u8;
        input.sample(0, sample(mask, 1024));
        input.sample(48, sample(mask, 1024));
        input.sample(90, sample(0, 0));
        assert_eq!(input.sample(180, sample(mask, 1024)), [None, None]);
        assert_eq!(input.sample(228, sample(mask, 1024)), [None, None]);
        assert_eq!(
            input.sample(270, sample(0, 0)),
            [
                None,
                Some(Gesture::Chord(Chord::BothEnds, ChordGesture::DoubleTap))
            ]
        );
    }

    #[test]
    fn crossing_channels_with_motion_still_produces_a_swipe() {
        let mut input = Touchbar::new();
        for (now, mask, position) in [
            (0, 1, 150),
            (16, 3, 500),
            (32, 3, 820),
            (48, 2, 1100),
            (64, 6, 1460),
            (80, 4, 1760),
        ] {
            assert_eq!(input.sample(now, sample(mask, position)), [None, None]);
        }
        assert_eq!(
            input.sample(96, sample(0, 0)),
            [None, Some(Gesture::SwipeRightThreeZones)]
        );
    }

    #[test]
    fn wake_mask_ignores_proximity_and_power_bits() {
        for mask in 0..=7 {
            assert_eq!(touch_mask(sample(mask, 300)[1] | 0xd5), mask);
        }
    }

    #[test]
    fn all_unreliable_status_flags_cancel_a_held_touch() {
        let mut input = Iqs323::default();
        for status in [STATUS_RESET, STATUS_ATI_ERROR, STATUS_ATI_ACTIVE] {
            let mut raw = sample(1, 200);
            assert_eq!(input.contact(0, raw), Contact::At(200));
            raw[0] = status;
            assert_eq!(input.contact(50, raw), Contact::Cancel);
            assert_eq!(input.contact(100, sample(0, 0)), Contact::Up);
        }
    }

    #[test]
    fn calibration_and_proximity_do_not_generate_touch_events() {
        let mut input = Touchbar::new();
        input.sample(0, sample(0b011, 500));
        assert_eq!(input.sample(50, [0x80, 0x0a, 0, 0, 0, 0]), [None, None]);
        assert_eq!(input.sample(700, [0, 0x15, 0, 0, 0, 0]), [None, None]);
        assert_eq!(input.sample(1000, sample(0, 0)), [None, None]);
    }
}
