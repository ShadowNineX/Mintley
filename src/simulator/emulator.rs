use std::{
    collections::VecDeque,
    fmt::Write as _,
    io::{self, BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use mintley::apps::settings as connectivity;
use mintley::os::session::Session;
use mintley::os::{
    app_ui::{self, Page, Toast},
    apps::{self, LOAD_CHUNK_BYTES, UserAppId},
    runtime::Event,
    wire::{self, Report},
};

enum Message {
    Ready,
    Report(Report),
    Radio(connectivity::Report),
    App(apps::Report),
    Trmnl(mintley::apps::trmnl::wire::Report),
    Page(Box<Page>),
    Toast(Box<Toast>),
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
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let message = if line.trim() == wire::READY {
                    Some(Message::Ready)
                } else if let Some(report) = connectivity::Report::from_line(&line) {
                    Some(Message::Radio(report))
                } else if let Some(report) = apps::decode_report(&line) {
                    Some(Message::App(report))
                } else if let Some(report) = mintley::apps::trmnl::wire::Report::decode(&line) {
                    Some(Message::Trmnl(report))
                } else if let Some(page) = app_ui::decode_page(&line) {
                    Some(Message::Page(Box::new(page)))
                } else if let Some(toast) = app_ui::decode_toast(&line) {
                    Some(Message::Toast(Box::new(toast)))
                } else {
                    wire::decode_report(&line).map(Message::Report)
                };
                if let Some(message) = message {
                    if sender.send(message).is_err() {
                        break;
                    }
                } else if line.trim() != wire::EXIT && !line.starts_with("MINTLEY TRMNL DATA ") {
                    eprintln!("{line}");
                }
            }
        });
        Ok(Self {
            child,
            input,
            messages,
            ready: false,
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

    pub fn send_app(&mut self, command: &str) -> io::Result<()> {
        if self.ready {
            self.input.write_all(command.as_bytes())?;
        }
        Ok(())
    }

    fn receive_app(&mut self, report: apps::Report) -> io::Result<()> {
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
                Message::App(report) => {
                    self.receive_app(report)?;
                    session.app(report);
                }
                Message::Trmnl(report) => session.trmnl(report),
                Message::Page(page) => session.page(page),
                Message::Toast(toast) => session.toast(toast, elapsed),
            }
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
