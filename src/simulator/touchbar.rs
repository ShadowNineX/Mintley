use minifb::{MouseButton, MouseMode, Window};
use mintley::drivers::display;
use mintley::os::touch::{Chord, ChordGesture, Contact, Gesture, GestureRecognizer};

use crate::{keyboard::Keyboard, peripherals};

pub struct Touchbar {
    recognizer: GestureRecognizer,
    mouse_was_down: bool,
    tracking_bar: bool,
    keyboard_chord: Option<Chord>,
}

impl Touchbar {
    pub fn touching(&self) -> bool {
        self.tracking_bar || self.keyboard_chord.is_some()
    }

    pub fn new() -> Self {
        Self {
            recognizer: GestureRecognizer::new(display::WIDTH),
            mouse_was_down: false,
            tracking_bar: false,
            keyboard_chord: None,
        }
    }

    pub fn poll(
        &mut self,
        window: &Window,
        keyboard: &Keyboard,
        focused: bool,
        input_time: u64,
        navigating: bool,
        typing: bool,
    ) -> Vec<Gesture> {
        let size = window.get_size();
        let mouse_down = window.get_mouse_down(MouseButton::Left);
        let pointer = window.get_unscaled_mouse_pos(MouseMode::Pass);
        let point = pointer.and_then(|point| peripherals::touch_x_at(point, size));
        let mut gestures = Vec::new();
        if focused {
            while let Some(chord) = keyboard.next_chord() {
                self.tracking_bar = false;
                self.keyboard_chord = chord;
                let contact = chord.map_or(Contact::Up, Contact::Chord);
                gestures.extend(
                    self.recognizer
                        .sample(input_time, contact)
                        .into_iter()
                        .flatten(),
                );
            }
        } else {
            keyboard.clear_chords();
            self.keyboard_chord = None;
            self.recognizer.cancel();
        }
        let contact = if !focused {
            self.tracking_bar = false;
            Contact::Cancel
        } else if let Some(chord) = self.keyboard_chord {
            self.tracking_bar = false;
            Contact::Chord(chord)
        } else if mouse_down {
            if !self.mouse_was_down {
                self.tracking_bar = point.is_some();
            }
            self.tracking_bar &= point.is_some();
            point
                .filter(|_| self.tracking_bar)
                .map_or(Contact::Cancel, Contact::At)
        } else {
            self.tracking_bar = false;
            Contact::Up
        };
        self.mouse_was_down = mouse_down;
        gestures.extend(
            self.recognizer
                .sample(input_time, contact)
                .into_iter()
                .flatten(),
        );
        if navigating {
            gestures.extend(self.recognizer.take_step(typing));
        }
        gestures
    }
}

pub fn describe(gesture: Gesture) -> String {
    match gesture {
        Gesture::Tap(zone) => format!("{zone:?} tap"),
        Gesture::DoubleTap(zone) => format!("{zone:?} double tap"),
        Gesture::Hold(zone) => format!("{zone:?} hold"),
        Gesture::Chord(chord, kind) => {
            let zones = match chord {
                Chord::LeftCenter => "Left + Center",
                Chord::CenterRight => "Center + Right",
                Chord::BothEnds => "Left + Right",
                Chord::All => "All zones",
            };
            let action = match kind {
                ChordGesture::Tap => "tap",
                ChordGesture::DoubleTap => "double tap",
                ChordGesture::Hold => "hold",
            };
            format!("{zones} {action}")
        }
        Gesture::SwipeLeft => "Swipe left".into(),
        Gesture::SwipeRight => "Swipe right".into(),
        Gesture::SwipeLeftTwoZones => "Swipe left across 2 zones".into(),
        Gesture::SwipeRightTwoZones => "Swipe right across 2 zones".into(),
        Gesture::SwipeLeftThreeZones => "Swipe left across 3 zones".into(),
        Gesture::SwipeRightThreeZones => "Swipe right across 3 zones".into(),
        Gesture::FlickLeft => "Flick left".into(),
        Gesture::FlickRight => "Flick right".into(),
    }
}
