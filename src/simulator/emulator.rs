use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::{self, BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use mintley::apps::{settings as connectivity, trmnl};
use mintley::os::session::Session;
use mintley::os::{
    app_ui::{self, Page, Toast},
    apps::{self, GUEST_LAUNCH_V1, GuestLaunch, GuestReport, LOAD_CHUNK_BYTES, UserAppId},
    permissions::{Prompt, Summary},
    runtime::Event,
    wire::{self, Report},
};

enum Message {
    Ready,
    GuestLaunchV1,
    Report(Report),
    Radio(connectivity::Report),
    App(apps::Report),
    Permission(Prompt),
    DismissPermission(u64),
    Access(Summary),
    Startup(apps::Startup),
    Home(mintley::os::home::Layout),
    TimeFormat(bool),
    Hostname(mintley::api::native::hostname::Hostname),
    HostnameSaveFailed,
    Clock(mintley::apps::clock::State),
    ClockSaveFailed,
    Ssh(mintley::os::ssh::State),
    EnrollmentDone,
    Trmnl(trmnl::PlayerUpdate),
    GuestPage(GuestLaunch, Box<Page>),
    GuestReport(GuestLaunch, GuestReport),
    LegacyPage(Box<Page>),
    Toast(Box<Toast>),
}

fn decode_guest_message(line: &str) -> Option<Message> {
    let (launch, payload) = apps::decode_guest_record(line)?;
    if let Some(page) = app_ui::decode_page(payload) {
        return Some(Message::GuestPage(launch, Box::new(page)));
    }
    let report = GuestReport::from_report(apps::decode_report(payload)?)?;
    Some(Message::GuestReport(launch, report))
}

struct Install {
    id: UserAppId,
    image: Vec<u8>,
    sent: usize,
    deadline: Instant,
}

pub struct Emulator {
    child: Child,
    input: ChildStdin,
    messages: Receiver<Message>,
    ready: bool,
    guest_launch_v1: bool,
    boot: bool,
    clock_loaded: bool,
    player_visible: bool,
    guest_visible: Option<UserAppId>,
    setup_started: Option<Instant>,
    trmnl_boot: Vec<String>,
    installs: VecDeque<Install>,
}

impl Emulator {
    pub fn spawn(
        command: &mut Command,
        installs: Vec<(UserAppId, Vec<u8>)>,
        trmnl_boot: Vec<String>,
    ) -> io::Result<Self> {
        let mut child = command
            .env_remove("MINTLEY_TRMNL_DEVICE_TOKEN")
            .env_remove("MINTLEY_TRMNL_ACCOUNT_TOKEN")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let input = child.stdin.take().expect("emulator stdin is piped");
        let output = child.stdout.take().expect("emulator stdout is piped");
        let (sender, messages) = mpsc::channel();
        thread::spawn(move || {
            let mut player = trmnl::wire::Reader::default();
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let message = if line.trim() == wire::READY {
                    Some(Message::Ready)
                } else if line.trim() == GUEST_LAUNCH_V1 {
                    Some(Message::GuestLaunchV1)
                } else if let Some(message) = decode_guest_message(&line) {
                    Some(message)
                } else if let Some(report) = connectivity::Report::from_line(&line) {
                    Some(Message::Radio(report))
                } else if let Some(report) = apps::decode_report(&line) {
                    Some(Message::App(report))
                } else if let Some(prompt) = Prompt::decode(&line) {
                    Some(Message::Permission(prompt))
                } else if let Some(token) = Prompt::dismissed(&line) {
                    Some(Message::DismissPermission(token))
                } else if let Some(access) = Summary::decode(&line) {
                    Some(Message::Access(access))
                } else if let Some(app) = line.trim().strip_prefix("MINTLEY STARTUP ") {
                    apps::Startup::parse(app).map(Message::Startup)
                } else if let Some(layout) = line.trim().strip_prefix("MINTLEY HOME ") {
                    mintley::os::home::Layout::parse(layout).map(Message::Home)
                } else if let Some(name) = line.trim().strip_prefix("MINTLEY HOSTNAME ") {
                    mintley::api::native::hostname::Hostname::parse(name).map(Message::Hostname)
                } else if line.trim() == "MINTLEY HOSTNAME_ERROR" {
                    Some(Message::HostnameSaveFailed)
                } else if let Some(format) = line.trim().strip_prefix("MINTLEY TIME_FORMAT ") {
                    match format {
                        "12" => Some(Message::TimeFormat(true)),
                        "24" => Some(Message::TimeFormat(false)),
                        _ => None,
                    }
                } else if let Some(state) = line.trim().strip_prefix("MINTLEY ALARMS ") {
                    mintley::apps::clock::State::parse(state).map(Message::Clock)
                } else if line.trim() == "MINTLEY ALARMS_ERROR" {
                    Some(Message::ClockSaveFailed)
                } else if let Some(state) = mintley::os::ssh::State::decode(&line) {
                    Some(Message::Ssh(state))
                } else if line.trim() == "MINTLEY SSH_SETUP_DONE" {
                    Some(Message::EnrollmentDone)
                } else if let Some(update) = player.feed(&line) {
                    Some(Message::Trmnl(update))
                } else if let Some(page) = app_ui::decode_page(&line) {
                    Some(Message::LegacyPage(Box::new(page)))
                } else if let Some(toast) = app_ui::decode_toast(&line) {
                    Some(Message::Toast(Box::new(toast)))
                } else {
                    wire::decode_report(&line).map(Message::Report)
                };
                if let Some(message) = message {
                    if sender.send(message).is_err() {
                        break;
                    }
                } else if line.trim() != wire::EXIT
                    && !line.starts_with("MINTLEY GUEST ")
                    && !line.starts_with("MINTLEY TRMNL DATA ")
                    && !line.starts_with("MINTLEY TRMNL IMAGE ")
                {
                    eprintln!("{line}");
                }
            }
        });
        Ok(Self {
            child,
            input,
            messages,
            ready: false,
            guest_launch_v1: false,
            boot: false,
            clock_loaded: false,
            player_visible: false,
            guest_visible: None,
            setup_started: None,
            trmnl_boot,
            installs: installs
                .into_iter()
                .map(|(id, image)| Install {
                    id,
                    image,
                    sent: 0,
                    deadline: Instant::now(),
                })
                .collect(),
        })
    }

    pub fn is_ready(&self) -> bool {
        self.ready
    }

    pub fn clock_ready(&self) -> bool {
        self.ready && self.clock_loaded
    }

    pub fn foreground(&mut self, session: &Session) -> io::Result<()> {
        let visible = session.trmnl_foreground();
        let guest = session.guest_foreground();
        if self.ready && self.guest_visible != guest {
            self.send_app(&format!(
                "~visible {}\n",
                guest.as_ref().map_or("-", UserAppId::as_str)
            ))?;
            self.guest_visible = guest;
        }
        if self.ready && self.player_visible != visible {
            self.send_app(if visible {
                "^foreground 1\n"
            } else {
                "^foreground 0\n"
            })?;
            self.player_visible = visible;
        }
        Ok(())
    }

    pub fn take_boot(&mut self) -> bool {
        std::mem::take(&mut self.boot)
    }

    pub fn setup_ssh(&mut self, session: &mut Session) -> io::Result<()> {
        use mintley::os::password;
        let code = password::code(crate::enrollment::random()?);
        // Only a verifier crosses the emulator link. Never echo the display code.
        let mut line = String::from("~ssh-setup ");
        for byte in password::digest(code.as_bytes()) {
            write!(&mut line, "{byte:02x}").unwrap();
        }
        line.push('\n');
        self.send_app(&line)?;
        self.setup_started = Some(Instant::now());
        session.ssh_setup(code.to_string());
        Ok(())
    }

    pub fn send_app(&mut self, command: &str) -> io::Result<()> {
        if self.ready {
            self.input.write_all(command.as_bytes())?;
        }
        Ok(())
    }

    pub fn run_guest(&mut self, launch: GuestLaunch) -> io::Result<()> {
        let command = if self.guest_launch_v1 {
            format!("~launch {launch}\n")
        } else {
            format!("~run {}\n", launch.id.as_str())
        };
        self.send_app(&command)
    }

    fn receive_app(&mut self, session: &mut Session, report: apps::Report) -> io::Result<()> {
        // An untagged close is a command acknowledgment. It has no launch owner.
        if report == apps::Report::Closed {
            return Ok(());
        }
        if let Some(guest_report) = GuestReport::from_report(report) {
            let launch = if self.guest_launch_v1 {
                None
            } else {
                session.guest_launch()
            };
            // Legacy firmware sends launch and package rejections in the same form.
            let global_rejection = matches!(report, apps::Report::Rejected(_))
                && (launch.is_none() || !self.installs.is_empty());
            if !global_rejection {
                if let Some(launch) = launch {
                    session.guest_report(launch, guest_report);
                }
                return Ok(());
            }
        }
        if let Some(install) = self.installs.front_mut() {
            match report {
                apps::Report::Received(received) if received == install.sent => {
                    let end = (received + LOAD_CHUNK_BYTES).min(install.image.len());
                    let command = if received == install.image.len() {
                        "~commit\n".into()
                    } else {
                        let mut command = String::from("~data ");
                        for byte in &install.image[received..end] {
                            write!(command, "{byte:02x}").unwrap();
                        }
                        command.push('\n');
                        command
                    };
                    install.sent = end;
                    install.deadline = Instant::now() + Duration::from_secs(8);
                    self.send_app(&command)?;
                }
                apps::Report::Installed | apps::Report::Rejected(_) => {
                    self.installs.pop_front();
                    self.begin_install()?;
                }
                _ => (),
            }
        }
        session.app(report);
        if report == apps::Report::CatalogEnd && self.installs.is_empty() {
            self.boot = true;
        }
        Ok(())
    }

    fn begin_install(&mut self) -> io::Result<()> {
        if let Some(install) = self.installs.front_mut() {
            install.deadline = Instant::now() + Duration::from_secs(8);
            let command = format!("~begin {} {}\n", install.id.as_str(), install.image.len());
            self.send_app(&command)?;
        }
        Ok(())
    }

    pub fn poll(&mut self, session: &mut Session, elapsed: Duration) -> io::Result<()> {
        // Preserve wire order. A guest page must be seen before its result.
        while let Ok(message) = self.messages.try_recv() {
            match message {
                Message::GuestLaunchV1 => self.guest_launch_v1 |= !self.ready,
                Message::Ready => {
                    self.ready = true;
                    session.set_asleep(false);
                    for command in self.trmnl_boot.drain(..) {
                        self.input.write_all(command.as_bytes())?;
                    }
                    self.begin_install()?;
                }
                Message::Report(Report::Frame(frame)) => session.timer(frame),
                Message::Report(Report::Power { asleep }) => session.set_asleep(asleep),
                Message::Report(Report::Chord(..)) => (),
                Message::Report(Report::Status(status)) => session.status(status),
                Message::Report(Report::Resources(resources)) => session.resources(resources),
                Message::Report(Report::NavigationHidden(hidden)) => {
                    session.set_navigation_hidden(hidden)
                }
                Message::Radio(report) => session.radio(report),
                Message::App(report) => self.receive_app(session, report)?,
                Message::Startup(app) => session.startup(app.0),
                Message::Home(layout) => session.home_layout(layout),
                Message::TimeFormat(enabled) => session.set_twelve_hour(enabled),
                Message::Hostname(name) => session.hostname_saved(name),
                Message::HostnameSaveFailed => session.hostname_save_failed(),
                Message::Clock(state) => {
                    session.restore_clock(state);
                    self.clock_loaded = true;
                }
                Message::ClockSaveFailed => session.clock_save_failed(),
                Message::Ssh(state) => session.ssh_status(state),
                Message::EnrollmentDone => {
                    self.setup_started = None;
                    session.dismiss_ssh_setup();
                }
                Message::Access(summary) => {
                    session.access(summary);
                }
                Message::DismissPermission(token) => session.dismiss_permission(token),
                Message::Permission(prompt) => {
                    if !session.permission(prompt) {
                        self.send_app(&format!("~answer {} back\n", prompt.token))?;
                    }
                }
                Message::Trmnl(report) => session.trmnl(report),
                Message::GuestPage(launch, page) if self.guest_launch_v1 => {
                    session.guest_page(launch, page);
                }
                Message::GuestReport(launch, report) if self.guest_launch_v1 => {
                    session.guest_report(launch, report);
                }
                Message::LegacyPage(page) if !self.guest_launch_v1 => {
                    if let Some(launch) = session.guest_launch() {
                        session.guest_page(launch, page);
                    }
                }
                Message::GuestPage(..) | Message::GuestReport(..) | Message::LegacyPage(_) => (),
                Message::Toast(toast) => session.toast(toast, elapsed),
            }
        }
        if self.setup_started.is_some_and(|at| {
            !session.ssh_setup_visible() || at.elapsed() >= Duration::from_secs(300)
        }) {
            self.setup_started = None;
            session.ssh_setup(String::new());
            self.send_app("~ssh-cancel\n")?;
        }
        if self.ready && session.take_resource_request() {
            self.send_app("?")?;
        }
        if self.ready
            && self
                .installs
                .front()
                .is_some_and(|install| Instant::now() >= install.deadline)
        {
            self.installs.pop_front();
            self.send_app("~cancel\n")?;
            self.begin_install()?;
            session.app(apps::Report::Rejected(apps::Failure::Transfer));
        }
        if let Some(status) = self.child.try_wait()? {
            return Err(io::Error::other(format!(
                "ESP32-S3 emulator exited with {status}"
            )));
        }
        Ok(())
    }

    pub fn send_event(&mut self, event: Event) -> io::Result<()> {
        if self.ready
            && let Some(byte) = wire::encode_event(event)
        {
            self.input.write_all(&[byte, b'\n'])?;
        }
        Ok(())
    }
}

impl Drop for Emulator {
    fn drop(&mut self) {
        // A graceful exit lets esp-emu flush the virtual flash image to disk.
        if self.input.write_all(b"q\n").is_ok() {
            let until = Instant::now() + Duration::from_secs(2);
            while Instant::now() < until {
                match self.child.try_wait() {
                    Ok(None) => thread::sleep(Duration::from_millis(20)),
                    _ => return,
                }
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tagged_guest_page_preserves_the_owner_and_an_empty_body() {
        let launch = GuestLaunch::parse("notes 7").unwrap();
        let message = decode_guest_message("MINTLEY GUEST notes 7 MINTLEY PAGE 4e6f746573 \r\n");
        assert!(matches!(message, Some(Message::GuestPage(owner, page))
            if owner == launch && page.title() == "Notes" && page.body().is_empty()));
    }

    #[test]
    fn tagged_rejections_are_guest_events_and_tagged_transfers_are_ignored() {
        let launch = GuestLaunch::parse("notes 7").unwrap();
        let rejection = decode_guest_message("MINTLEY GUEST notes 7 MINTLEY APP REJECTED invalid");
        assert!(
            matches!(rejection, Some(Message::GuestReport(owner, GuestReport::Rejected(apps::Failure::Invalid)))
            if owner == launch)
        );
        assert!(decode_guest_message("MINTLEY GUEST notes 7 MINTLEY APP RECEIVED 64").is_none());
    }
}
