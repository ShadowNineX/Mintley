use super::*;
use crate::os::touch::{ChordGesture, Gesture, GestureRecognizer};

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
fn navigation_decodes_every_swipe_span_without_a_stray_tap() {
    use Gesture::*;
    // Both directions in every single zone, both adjacent pairs and the
    // full strip. Run either side of the 250 ms flick boundary.
    for (start, end, slow, fast) in [
        (100, 550, SwipeRight, FlickRight),
        (550, 100, SwipeLeft, FlickLeft),
        (780, 1250, SwipeRight, FlickRight),
        (1250, 780, SwipeLeft, FlickLeft),
        (1490, 1980, SwipeRight, FlickRight),
        (1980, 1490, SwipeLeft, FlickLeft),
        (300, 1024, SwipeRightTwoZones, SwipeRightTwoZones),
        (1024, 300, SwipeLeftTwoZones, SwipeLeftTwoZones),
        (1024, 1710, SwipeRightTwoZones, SwipeRightTwoZones),
        (1710, 1024, SwipeLeftTwoZones, SwipeLeftTwoZones),
        (300, 1710, SwipeRightThreeZones, SwipeRightThreeZones),
        (1710, 300, SwipeLeftThreeZones, SwipeLeftThreeZones),
    ] {
        for (duration, expected) in [(249, fast), (250, slow)] {
            let mut input = TouchStream::default();
            for (ms, position) in [(0, start), (80, (start + end) / 2), (160, end)] {
                let mask = 1 << (u32::from(position) * 3 / SLIDER_WIDTH);
                assert_eq!(input.sample(ms, Some(sample(mask, position))), [None; 2]);
                assert_eq!(input.take_step(true), None);
            }
            assert_eq!(
                input.sample(duration, Some(sample(0, 0))),
                [None, Some(expected)]
            );
            assert_eq!(input.take_step(true), None);
            assert_eq!(input.sample(900, None), [None; 2]);
        }
    }
}

#[test]
fn ignored_keyboard_taps_cannot_leak_into_a_later_menu() {
    let mut input = TouchStream::default();
    for ms in [0, 95, 190] {
        input.sample(ms, Some(sample(2, 1024)));
        assert_eq!(input.sample(ms + 45, Some(sample(0, 0))), [None; 2]);
        assert_eq!(
            input.take_step(true),
            Some(Gesture::Tap(crate::os::touch::Zone::Center))
        );
    }
    assert_eq!(input.sample(700, None), [None; 2]);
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

#[test]
fn no_sample_advances_hold_and_pending_tap_but_does_not_release() {
    use crate::os::touch::Zone;
    let mut stream = TouchStream::default();
    let down = sample(1, 200);
    let up = sample(0, 0);
    stream.sample(0, Some(down));
    assert_eq!(
        stream.sample(700, None),
        [None, Some(Gesture::Hold(Zone::Left))]
    );
    assert!(!stream.idle());
    stream.sample(800, Some(up));
    stream.sample(1000, Some(down));
    stream.sample(1050, Some(up));
    assert_eq!(stream.sample(1500, None)[0], Some(Gesture::Tap(Zone::Left)));
}

#[test]
fn confirmation_discards_pending_and_held_taps_but_accepts_the_first_new_one() {
    use crate::os::touch::Zone;
    let up = Some(sample(0, 0));
    let center = Some(sample(2, 1024));
    for held in [false, true] {
        let mut stream = TouchStream::default();
        stream.sample(0, center);
        if !held {
            stream.sample(40, up);
        }
        stream.after_confirmation_draw();
        assert_eq!(stream.idle(), !held);
        if held {
            assert_eq!(stream.sample(90, up), [None; 2]);
        }
        assert_eq!(stream.sample(550, None), [None; 2]);
        stream.sample(600, center);
        stream.sample(650, up);
        assert_eq!(
            stream.sample(1100, None)[0],
            Some(Gesture::Tap(Zone::Center))
        );
    }
}

#[test]
fn wake_contact_cannot_open_an_app_and_recovery_waits_for_release() {
    let mut stream = TouchStream::default();
    stream.wait_for_release();
    assert_eq!(stream.sample(10, None), [None; 2]);
    assert!(!stream.idle());
    stream.sample(20, Some(sample(2, 1024)));
    assert_eq!(stream.sample(800, None), [None; 2]);
    stream.sample(810, Some(sample(0, 0)));
    assert!(stream.idle());
    assert_eq!(stream.sample(1200, None), [None; 2]);
}
