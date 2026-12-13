//! Dispatch a console byte to its current owner before interpreting shortcuts.
//! An IQS323 sample may complete two gestures, in recognition order.

use crate::drivers::touchbar::{Sample, TouchInput};
use crate::trmnl;
use mintley::drivers::iqs323::TouchStream;
use mintley::os::{runtime::Event, touch::Gesture, wire};

use crate::os::{
    app_runtime::AppHost,
    services::{radio::Radio, ssh},
};

fn service(line: &str, asleep: bool) -> bool {
    if matches!(line, "hide-nav 0" | "hide-nav 1") {
        use super::storage::NavigationSettings;
        if !asleep && NavigationSettings::save(line == "hide-nav 1").is_err() {
            println!("MINTLEY ERROR saving navigation setting");
        }
        println!(
            "{}",
            wire::Report::NavigationHidden(NavigationSettings::hidden())
        );
        return true;
    }
    if line == "app-local-http" {
        super::packages::enable_local_http();
        return true;
    }
    ssh::handle(line, asleep)
}

pub struct Input {
    touch: TouchInput,
    stream: TouchStream,
}

impl Input {
    pub fn new() -> Self {
        Self {
            touch: TouchInput::default(),
            stream: TouchStream::default(),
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
                    Some(byte) if apps.handle(byte, asleep, service) => Event::Tick,
                    Some(byte) if radio.handle(byte) => Event::Tick,
                    Some(byte) if trmnl.handle(byte) => Event::Tick,
                    Some(b'&') => {
                        self.touch.start_frame();
                        Event::Tick
                    }
                    Some(b'q') => return None,
                    Some(b'?') if !asleep => {
                        println!("{}", wire::Report::Resources(super::services::resources()));
                        Event::Tick
                    }
                    input => input.and_then(wire::decode_event).unwrap_or(Event::Tick),
                };
                (event, [None, None])
            };
        Some(core::iter::once(event).chain(gestures.into_iter().flatten().map(Event::Touch)))
    }

    fn recognize(&mut self, sample: Sample) -> [Option<Gesture>; 2] {
        self.stream
            .sample(sample.timestamp_ms, Some(sample.registers))
    }
}
