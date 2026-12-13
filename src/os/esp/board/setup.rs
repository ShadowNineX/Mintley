//! Optional local provisioning. The OS never waits for a USB handshake.
use super::{Board, ssh};
use crate::drivers::usb::Console;
use crate::os::services::usb_shell;

pub(super) struct Setup {
    usb: Option<Console>,
    shell: Option<std::thread::JoinHandle<()>>,
    line: Vec<u8>,
}

impl Setup {
    pub fn open() -> Self {
        Self {
            usb: Console::open()
                .inspect_err(|err| eprintln!("USB unavailable ({err})"))
                .ok(),
            shell: None,
            line: Vec::new(),
        }
    }

    pub fn poll(&mut self, board: &mut Board) -> bool {
        // Exactly one owner of stdin at a time. Stay awake through a session.
        if let Some(worker) = &self.shell {
            if worker.is_finished() {
                let _ = self.shell.take().unwrap().join();
            }
            return true;
        }
        let Some(usb) = &self.usb else { return false };
        if super::reboot::pending().is_some() {
            return true;
        }
        let mut bytes = [0; 64];
        let count = usb.read(&mut bytes);
        for (index, &byte) in bytes[..count].iter().enumerate() {
            match byte {
                b'\r' | b'\n' => {
                    if self.line.len() <= 1024
                        && let Ok(line) = std::str::from_utf8(&self.line)
                    {
                        if let Some(time) = line.strip_prefix('@') {
                            if board.clock.set_usb(time).is_some() {
                                println!("MINTLEY X time set");
                            }
                        } else if line == "~shell" && !board.device.is_asleep() {
                            let rest = &bytes[index + 1..count];
                            match usb_shell::start(rest) {
                                Ok(worker) => self.shell = Some(worker),
                                Err(_) => println!("Could not start USB shell"),
                            }
                            self.line.clear();
                            return true;
                        } else if line == "~flash-mode" {
                            board.flash_requested = true;
                        } else if let Some(command) = line.strip_prefix("~ssh-") {
                            ssh::handle(&format!("ssh-{command}"), board.device.is_asleep());
                        } else if line.starts_with('^') {
                            for byte in line.bytes().chain([b'\n']) {
                                board.player.handle(byte);
                            }
                        }
                    }
                    self.line.fill(0);
                    self.line.clear();
                }
                _ if self.line.len() <= 1024 => self.line.push(byte),
                _ => {}
            }
        }
        count > 0
    }

    pub fn shell_active(&self) -> bool {
        self.shell.is_some()
    }
}
