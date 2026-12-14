//! Optional local provisioning. The OS never waits for a USB handshake.
use super::{Board, ssh};
use crate::drivers::usb::Console;
use crate::os::services::usb_shell::Worker;
use std::sync::mpsc::TryRecvError;

pub(super) struct Setup {
    usb: Option<Console>,
    shell: Option<Worker>,
    line: Vec<u8>,
}

impl Setup {
    pub fn open() -> Self {
        let usb = Console::open()
            .inspect_err(|err| eprintln!("USB unavailable ({err})"))
            .ok();
        Self {
            shell: usb.as_ref().and_then(|_| Self::worker()),
            usb,
            line: Vec::new(),
        }
    }

    fn worker() -> Option<Worker> {
        Worker::spawn()
            .inspect_err(|err| eprintln!("Could not start USB shell ({err})"))
            .ok()
    }

    pub fn poll(&mut self, board: &mut Board, panel: &mut super::Panel) -> bool {
        // Exactly one owner of stdin at a time. Stay awake through a session.
        if self.usb.is_none()
            && let Some(worker) = &self.shell
        {
            match worker.released() {
                Ok(console) => self.usb = Some(console),
                Err(TryRecvError::Empty) => (),
                Err(TryRecvError::Disconnected) => *self = Self::open(),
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
                            if self.shell.is_none() {
                                self.shell = Self::worker();
                            }
                            if let Some(worker) = &self.shell
                                && let Err(console) = worker.begin(self.usb.take().unwrap(), rest)
                            {
                                self.usb = Some(console);
                                self.shell = None;
                                eprintln!("USB shell worker stopped");
                            }
                            self.line.clear();
                            return true;
                        } else if let Some(count) = line.strip_prefix("~marker-erase ") {
                            // Volatile panel diagnostic. Never write a setting or redraw here.
                            if let Ok(passes) = count.parse::<u8>()
                                && panel.set_marker_erase(passes)
                            {
                                println!("MINTLEY X marker erase {passes}");
                            } else {
                                println!("MINTLEY X marker erase expected 3..8");
                            }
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
        self.shell.is_some() && self.usb.is_none()
    }
}
