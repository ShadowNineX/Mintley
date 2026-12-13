//! Dispatch a console byte to its current owner before interpreting shortcuts.
//! An IQS323 sample may complete two gestures, in recognition order.

use mintley_core::{
    runtime::Event,
    touch::{Contact, Gesture, GestureRecognizer},
    wire,
};
use mintley_drivers::iqs323::{Iqs323, SLIDER_WIDTH};
use mintley_esp_drivers::touchbar::{Sample, TouchInput};
use mintley_trmnl_esp as trmnl;

use crate::{
    app_runtime::AppHost,
    services::{radio::Radio, ssh},
};

pub struct Input {
    touch: TouchInput,
    sensor: Iqs323,
    recognizer: GestureRecognizer,
}

impl Input {
    pub fn new() -> Self {
        Self {
            touch: TouchInput::default(),
            sensor: Iqs323::default(),
            recognizer: GestureRecognizer::new(SLIDER_WIDTH),
        }
    }

    /// None signals an explicit quit. Tick still runs during multi-byte transfers.
    pub fn receive(
        &mut self,
        byte: Option<u8>,
        asleep: bool,
        apps: &mut AppHost,
        radio: &mut Radio,
        trmnl: &mut trmnl::App,
    ) -> Option<impl Iterator<Item = Event>> {
        let (event, gestures) =
            if let Some(sample) = byte.and_then(|value| self.touch.receive(value)) {
                (
                    Event::Tick,
                    sample.map_or([None, None], |sample| self.recognize(sample)),
                )
            } else {
                let event = match byte {
                    Some(byte) if trmnl.receiving() && trmnl.handle(byte) => Event::Tick,
                    Some(byte) if apps.handle(byte, asleep, ssh::handle) => Event::Tick,
                    Some(byte) if radio.handle(byte) => Event::Tick,
                    Some(byte) if trmnl.handle(byte) => Event::Tick,
                    Some(b'&') => {
                        self.touch.start_frame();
                        Event::Tick
                    }
                    Some(b'q') => return None,
                    input => input.and_then(wire::decode_event).unwrap_or(Event::Tick),
                };
                (event, [None, None])
            };
        Some(core::iter::once(event).chain(gestures.into_iter().flatten().map(Event::Touch)))
    }

    fn recognize(&mut self, sample: Sample) -> [Option<Gesture>; 2] {
        let at = sample.timestamp_ms;
        match self.sensor.contact(at, sample.registers) {
            Contact::Cancel => {
                self.recognizer.cancel();
                [None, None]
            }
            contact => self.recognizer.sample(at, contact),
        }
    }
}
