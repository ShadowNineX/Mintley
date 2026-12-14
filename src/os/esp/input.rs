//! Dispatch a console byte to its current owner before interpreting shortcuts.
//! An IQS323 sample may complete two gestures, in recognition order.

use crate::drivers::touchbar::{Sample, TouchInput};
use crate::{reports, trmnl};
use mintley::drivers::iqs323::TouchStream;
use mintley::os::{runtime::Event, touch::Gesture, wire};

use crate::os::{
    app_runtime::AppHost,
    services::{radio::Radio, ssh},
};

fn service(line: &str, asleep: bool, radio: &mut Radio) -> bool {
    if let Some(value) = line.strip_prefix("hostname ") {
        if !asleep
            && let Some(name) = mintley::api::native::hostname::Hostname::parse(value)
            && super::storage::save_hostname(name.clone()).is_ok()
        {
            radio.set_hostname(&name);
            println!("MINTLEY HOSTNAME {}", name.display());
        } else {
            println!("MINTLEY HOSTNAME_ERROR");
        }
        return true;
    }
    if let Some(value) = line.strip_prefix("alarms ") {
        if mintley::apps::clock::State::parse(value)
            .is_none_or(|state| super::storage::save_clock(state).is_err())
        {
            println!("MINTLEY ALARMS_ERROR");
        }
        return true;
    }
    match line {
        "ssh-on" | "ssh-off" => {
            ssh::set_enabled(line == "ssh-on", asleep);
            return true;
        }
        "ssh-cancel" => {
            ssh::cancel_setup();
            return true;
        }
        _ => (),
    }
    if let Some(value) = line.strip_prefix("ssh-setup ") {
        if !asleep && value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
            let mut verifier = [0u8; 32];
            for (i, pair) in value.as_bytes().as_chunks::<2>().0.iter().enumerate() {
                verifier[i] = u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap();
            }
            if ssh::password::begin(verifier) {
                ssh::set_enabled(true, false);
            } else {
                reports::publish(reports::Event::SshSetupDone);
            }
        }
        return true;
    }
    if let Some(text) = line.strip_prefix("home ") {
        use super::storage;
        if !asleep
            && let Some(layout) = mintley::os::home::Layout::parse(text)
            && storage::save_home(layout).is_err()
        {
            println!("MINTLEY ERROR saving home layout");
        }
        println!("MINTLEY HOME {}", storage::home_layout().encode_text());
        return true;
    }
    if let Some(target) = line.strip_prefix("startup ") {
        use super::storage;
        if !asleep
            && let Some(startup) = mintley::os::apps::Startup::parse(target)
            && storage::save_startup(startup).is_err()
        {
            println!("MINTLEY ERROR saving startup setting");
        }
        println!("MINTLEY STARTUP {}", storage::startup().token());
        return true;
    }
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
    if matches!(line, "time-format 12" | "time-format 24") {
        use super::storage::TimeFormatSettings;
        if !asleep && TimeFormatSettings::save(line == "time-format 12").is_err() {
            println!("MINTLEY ERROR saving time format");
        }
        println!(
            "MINTLEY TIME_FORMAT {}",
            if TimeFormatSettings::twelve_hour() {
                12
            } else {
                24
            }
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
        let (event, gestures) = if let Some(sample) =
            byte.and_then(|value| self.touch.receive(value))
        {
            (
                Event::Tick,
                sample.map_or([None, None], |sample| self.recognize(sample)),
            )
        } else {
            let event = match byte {
                Some(byte) if trmnl.receiving() && trmnl.handle(byte) => Event::Tick,
                Some(byte)
                    if apps.handle(byte, asleep, |line, asleep| service(line, asleep, radio)) =>
                {
                    Event::Tick
                }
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
