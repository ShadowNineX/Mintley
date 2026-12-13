use std::{io, time::Duration};

use mintley::os::session::{Effect, Session};
use mintley::os::{
    runtime::{Device, Event},
    status::DeviceStatus,
    touch::Gesture,
};

use crate::{emulator::Emulator, store::Store, touchbar::describe};

pub enum Target {
    Native(Device<Store>),
    Esp(Emulator),
}

impl Target {
    pub fn poll(
        &mut self,
        session: &mut Session,
        now_ms: u64,
        elapsed: Duration,
    ) -> io::Result<()> {
        match self {
            Self::Native(device) => {
                session.set_available(false);
                session.status(DeviceStatus::at(now_ms, 0, Some(100), false));
                native_event(device, session, now_ms, Event::Tick)
            }
            Self::Esp(emu) => {
                emu.poll(session, elapsed)?;
                session.set_available(emu.is_ready());
                Ok(())
            }
        }
    }

    /// Return false only on an explicit exit request.
    pub fn apply(
        &mut self,
        session: &mut Session,
        now_ms: u64,
        effect: Effect,
    ) -> io::Result<bool> {
        match (self, effect) {
            (_, Effect::Exit) => return Ok(false),
            (Self::Native(device), Effect::Device(event)) => {
                native_event(device, session, now_ms, event)?
            }
            (Self::Esp(emu), Effect::Device(event)) => emu.send_event(event)?,
            (Self::Esp(emu), Effect::HideNavigation(hidden)) => {
                emu.send_app(&format!("~hide-nav {}\n", u8::from(hidden)))?;
            }
            (Self::Native(device), Effect::HideNavigation(hidden)) => {
                device.storage().save_navigation(hidden)?;
                session.set_navigation_hidden(hidden);
            }
            (Self::Esp(emu), Effect::Radio(command)) => emu.send_app(&command.encode())?,
            (Self::Esp(emu), Effect::Trmnl(command)) => emu.send_app(&command)?,
            (Self::Esp(emu), Effect::Run(id)) => {
                emu.send_app(&format!("~run {}\n", id.as_str()))?
            }
            (Self::Esp(emu), Effect::Close) => emu.send_app("~close\n")?,
            (Self::Esp(emu), Effect::Remove(id)) => {
                emu.send_app(&format!("~uninstall {}\n", id.as_str()))?
            }
            (_, Effect::None | Effect::EnterFlashMode) | (Self::Native(_), _) => {}
        }
        Ok(true)
    }

    pub fn title(&self, gesture: Option<Gesture>, asleep: bool) -> String {
        let mode = match self {
            Self::Native(_) => "Desktop",
            Self::Esp(emu) if !emu.is_ready() => return "Mintley | Booting ESP32-S3".into(),
            Self::Esp(_) => "ESP32-S3",
        };
        let controls = if asleep {
            "Asleep · S or touchbar to wake"
        } else {
            "N Settings · Esc Back"
        };
        match gesture {
            Some(gesture) => format!("Mintley | {mode} | {} | {controls}", describe(gesture)),
            None => format!("Mintley | {mode} | {controls}"),
        }
    }
}

fn native_event(
    device: &mut Device<Store>,
    session: &mut Session,
    now_ms: u64,
    event: Event,
) -> io::Result<()> {
    if let Some(view) = device.handle(now_ms, event)? {
        session.timer(view);
    }
    session.set_asleep(device.is_asleep());
    Ok(())
}
