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
