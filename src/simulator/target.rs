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
                #[cfg(windows)]
                let offset = crate::windows::utc_offset_minutes()
                    .and_then(|value| i16::try_from(value).ok())
                    .unwrap_or(0);
                #[cfg(not(windows))]
                let offset = 0;
                session.status(DeviceStatus::at(now_ms, offset, Some(100), false));
                if session.clock_tick(now_ms, elapsed) && device.is_asleep() {
                    native_event(device, session, now_ms, Event::ToggleSleep)?;
                }
                native_event(device, session, now_ms, Event::Tick)
            }
            Self::Esp(emu) => {
                emu.poll(session, elapsed)?;
                if emu.clock_ready() && session.clock_tick(now_ms, elapsed) && session.is_asleep() {
                    emu.send_event(Event::ToggleSleep)?;
                }
                session.set_available(emu.is_ready());
                emu.foreground(session)?;
                if emu.take_boot() {
                    let effect = session.boot();
                    self.apply(session, now_ms, effect)?;
                }
                Ok(())
            }
        }
    }

    /// Persist only edits emitted by the Clock; failures remain visible in UI.
    pub fn save_clock(&mut self, session: &mut Session) {
        if let Self::Esp(emu) = &*self
            && !emu.clock_ready()
        {
            return;
        }
        let Some(state) = session.take_clock_save() else {
            return;
        };
        let result = match self {
            Self::Native(device) => device.storage().save_clock(state),
            Self::Esp(emu) => emu.send_app(&format!("~alarms {}\n", state.encode_text())),
        };
        if result.is_err() {
            session.clock_save_failed();
        }
    }

    /// Return false only on an explicit exit request.
    pub fn apply(
        &mut self,
        session: &mut Session,
        now_ms: u64,
        effect: Effect,
    ) -> io::Result<bool> {
        if let Self::Esp(emu) = self {
            emu.foreground(session)?;
        }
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
            (Self::Esp(emu), Effect::SetTwelveHour(enabled)) => {
                emu.send_app(if enabled {
                    "~time-format 12\n"
                } else {
                    "~time-format 24\n"
                })?;
            }
            (Self::Native(device), Effect::SetTwelveHour(enabled)) => {
                device.storage().save_twelve_hour(enabled)?;
                session.set_twelve_hour(enabled);
            }
            (Self::Esp(emu), Effect::SetHostname(name)) => {
                emu.send_app(&format!("~hostname {}\n", name.display()))?;
            }
            (Self::Native(device), Effect::SetHostname(name)) => {
                if device.storage().save_hostname(&name).is_ok() {
                    session.hostname_saved(name);
                } else {
                    session.hostname_save_failed();
                }
            }
            (Self::Esp(emu), Effect::Radio(command)) => emu.send_app(&command.encode())?,
            (Self::Esp(emu), Effect::SetSsh(enabled)) => {
                emu.send_app(if enabled { "~ssh-on\n" } else { "~ssh-off\n" })?
            }
            (Self::Esp(emu), Effect::SetupSsh) => emu.setup_ssh(session)?,
            (Self::Esp(emu), Effect::Answer(token, choice)) => {
                emu.send_app(&format!("~answer {token} {}\n", choice.token()))?
            }
            (Self::Esp(emu), Effect::InspectAccess(app)) => {
                emu.send_app(&format!("~inspect {}\n", app.id()))?
            }
            (Self::Esp(emu), Effect::StopService(token)) => {
                emu.send_app(&format!("~stop-service {token}\n"))?
            }
            (Self::Esp(emu), Effect::ChangeAccess(token, p, choice)) => emu.send_app(&format!(
                "~change {token} {} {}\n",
                p as u8,
                choice.map_or("ask", |v| v.token())
            ))?,
            (Self::Esp(emu), Effect::ChangeScopedAccess(token, p, scope, choice)) => {
                emu.send_app(&format!(
                    "~change {token} {} {} {}\n",
                    p as u8,
                    choice.token(),
                    scope.encode()
                ))?
            }
            (Self::Esp(emu), Effect::SetStartup(app)) => emu.send_app(&format!(
                "~startup {}\n",
                mintley::os::apps::Startup(app).token()
            ))?,
            (Self::Esp(emu), Effect::SetHome(layout)) => {
                emu.send_app(&format!("~home {}\n", layout.encode_text()))?
            }
            (Self::Native(device), Effect::SetHome(layout)) => {
                device.storage().save_home(layout)?;
                session.home_layout(layout);
            }
            (Self::Native(device), Effect::SetStartup(app)) => {
                device
                    .storage()
                    .save_startup(mintley::os::apps::Startup(app))?;
                session.startup(app);
            }
            (_, Effect::BuiltinCommand(id, command)) => {
                session.dispatch_builtin(id, command);
            }
            (Self::Esp(emu), Effect::Trmnl(command)) => {
                emu.send_app(&mintley::apps::trmnl::wire::encode_command(command))?
            }
            (Self::Esp(emu), Effect::Run(launch)) => emu.run_guest(launch)?,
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
