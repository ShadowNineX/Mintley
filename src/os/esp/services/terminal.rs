use mintley::os::history::{Escape, History, Key};
use std::{
    ffi::CStr,
    io::{self, Read, Write},
    time::{Duration, Instant},
};

use super::{
    radio::console::{self, Action, Password},
    reboot,
    shell::{CLEAR_SCREEN, Session},
};
#[path = "terminal/password.rs"]
mod password;
pub(super) use password::run_setup;

pub(super) const COMMAND_LIMIT: usize = 256;
pub(super) const OUTPUT_LIMIT: usize = 16 * 1024;
pub(super) const IDLE_TIMEOUT: Duration = Duration::from_secs(120);

pub(super) trait Transport: Read + Write {
    fn stopping(&self) -> bool;
    fn reset_budget(&mut self);
}

const PROMPT: &[u8] = b"mintley> ";

fn password_command(line: &[u8]) -> bool {
    let start = line
        .iter()
        .position(|byte| *byte != b' ')
        .unwrap_or(line.len());
    &line[start..] == b"passwd"
}

pub(super) fn run(channel: &mut impl Transport) -> io::Result<i32> {
    let mut shell = Session::open().ok_or_else(|| io::Error::other("Could not start shell"))?;
    shell.interactive = true;
    let mut secret: Option<(Vec<u8>, Password)> = None;
    let mut password_change: Option<password::Change> = None;
    let mut passwd_extra = false;
    let mut last_tab = false;
    let mut command = [0; COMMAND_LIMIT];
    let mut size = 0;
    let mut overflow = false;
    let mut after_cr = false;
    let mut escape = Escape::default();
    let mut history = History::default();
    let mut deadline = Instant::now() + IDLE_TIMEOUT;
    channel.write_all(PROMPT)?;

    let mut input = password::Wipe::<128>::new();
    while !channel.stopping() && reboot::pending().is_none() && Instant::now() < deadline {
        channel.flush()?;
        input.clear();
        let count = match channel.read(&mut input.0) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error)
                if error.kind() == io::ErrorKind::Interrupted && password_change.is_some() =>
            {
                break;
            }
            Err(error) => return Err(error),
        };
        deadline = Instant::now() + IDLE_TIMEOUT;
        for &byte in &input.0[..count] {
            if byte == b'\n' && after_cr {
                after_cr = false;
                continue;
            }
            after_cr = byte == b'\r';
            if let Some(change) = password_change.as_mut() {
                match change.feed(byte, channel)? {
                    password::ResultState::Waiting => (),
                    password::ResultState::Changed | password::ResultState::Cancelled => {
                        password_change = None;
                        channel.reset_budget();
                        channel.write_all(PROMPT)?;
                        // Do not interpret trailing bytes from a hidden-input
                        // packet as commands after the password flow ends.
                        break;
                    }
                }
                continue;
            }
            if passwd_extra && !matches!(byte, b'\r' | b'\n' | 3) {
                continue;
            }
            let repeated_tab = last_tab;
            last_tab = byte == b'\t';
            let key = escape.feed(byte);
            if let Some((_, password)) = secret.as_mut() {
                let Key::Byte(byte) = key else { continue };
                match byte {
                    b'\r' | b'\n' | 3 | 4 => {
                        let (ssid, password) = secret.take().unwrap();
                        channel.write_all(b"\r\n")?;
                        if matches!(byte, 3 | 4) {
                            channel.write_all(b"Cancelled\r\n")?;
                        } else if password.0.is_empty() || (8..=63).contains(&password.0.len()) {
                            console::submit(
                                mintley::os::wire::Radio::Wifi,
                                Action::Join(ssid, password),
                                &mut TerminalWriter {
                                    channel,
                                    after_cr: false,
                                },
                            );
                        } else {
                            channel
                                .write_all(b"Expected 8-63 bytes or blank for open Wi-Fi.\r\n")?;
                        }
                        channel.write_all(PROMPT)?;
                    }
                    8 | 127 => {
                        while let Some(last) = password.0.pop() {
                            if last & 0xc0 != 0x80 {
                                break;
                            }
                        }
                    }
                    32..=255 if password.0.len() < 64 => password.0.push(byte),
                    _ => {}
                }
                continue;
            }
            let byte = match key {
                Key::Ignore => continue,
                Key::Byte(byte) => byte,
                Key::Older | Key::Newer => {
                    if overflow {
                        continue;
                    }
                    let selected = if key == Key::Older {
                        history.older(&command[..size])
                    } else {
                        history.newer()
                    };
                    if let Some(line) = selected {
                        size = line.len();
                        command[..size].copy_from_slice(line);
                        channel.reset_budget();
                        channel.write_all(b"\r\x1b[2K")?;
                        channel.write_all(PROMPT)?;
                        channel.write_all(line)?;
                    }
                    continue;
                }
            };
            if matches!(byte, b'\r' | b'\n' | 3) {
                channel.reset_budget();
                if byte == 3 {
                    channel.write_all(b"^C\r\n")?;
                } else {
                    channel.write_all(b"\r\n")?;
                    if overflow {
                        channel.write_all(b"Command too long\r\n")?;
                    } else if passwd_extra {
                        channel.write_all(b"Usage: passwd\r\n")?;
                    } else if size > 0 {
                        command[size] = 0;
                        let line = CStr::from_bytes_with_nul(&command[..=size])
                            .map_err(io::Error::other)?;
                        if line == c"exit" {
                            return Ok(0);
                        }
                        if password_command(line.to_bytes()) {
                            password_change = Some(password::Change::begin(channel, false)?);
                        } else {
                            history.remember(line.to_bytes());
                            shell.run(
                                line,
                                &mut TerminalWriter {
                                    channel,
                                    after_cr: false,
                                },
                            );
                        }
                        if reboot::pending().is_some() {
                            channel.flush()?;
                            return Ok(0);
                        }
                    }
                }
                size = 0;
                overflow = false;
                passwd_extra = false;
                history.reset();
                channel.reset_budget();
                if password_change.is_some() {
                    // The hidden prompt has already been written.
                } else if let Some(ssid) = shell.password_for.take() {
                    secret = Some((ssid, Password(Vec::with_capacity(64))));
                    channel.write_all(b"Wi-Fi password (hidden, blank for open): ")?;
                } else {
                    channel.write_all(PROMPT)?;
                }
            } else if byte == 4 && size == 0 && !overflow {
                return Ok(0);
            } else if !overflow {
                match byte {
                    b'\t' if password_command(&command[..size]) => passwd_extra = true,
                    b'\t' => {
                        let matches = shell.complete(&command[..size]);
                        let suffix = matches.suffix.as_bytes();
                        if !suffix.is_empty() && size + suffix.len() < COMMAND_LIMIT {
                            command[size..size + suffix.len()].copy_from_slice(suffix);
                            size += suffix.len();
                            channel.write_all(suffix)?;
                        } else if repeated_tab && matches.choices.len() > 1 {
                            channel.reset_budget();
                            channel.write_all(b"\r\n")?;
                            for name in matches.choices {
                                channel.write_all(name.as_bytes())?;
                                channel.write_all(b"  ")?;
                            }
                            if matches.truncated {
                                channel.write_all(b"...")?;
                            }
                            channel.write_all(b"\r\n")?;
                            channel.write_all(PROMPT)?;
                            channel.write_all(&command[..size])?;
                        }
                    }
                    12 => {
                        // Ctrl+L redraws the current line without submitting it.
                        channel.reset_budget();
                        channel.write_all(CLEAR_SCREEN)?;
                        channel.write_all(PROMPT)?;
                        channel.write_all(&command[..size])?;
                    }
                    8 | 127 if size > 0 => {
                        size -= 1;
                        while size > 0 && command[size] & 0xc0 == 0x80 {
                            size -= 1;
                        }
                        channel.write_all(b"\x08 \x08")?;
                    }
                    127 => (),
                    b' ' if password_command(&command[..size]) => passwd_extra = true,
                    32..=255 if size + 1 == COMMAND_LIMIT => overflow = true,
                    32..=255 => {
                        command[size] = byte;
                        size += 1;
                        channel.write_all(&[byte])?;
                    }
                    _ => (),
                }
            }
        }
    }
    Ok(0)
}

struct TerminalWriter<'a> {
    channel: &'a mut dyn Write,
    after_cr: bool,
}

impl Write for TerminalWriter<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let mut start = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            if byte == b'\n' && !self.after_cr {
                self.channel.write_all(&bytes[start..index])?;
                self.channel.write_all(b"\r\n")?;
                start = index + 1;
            }
            self.after_cr = byte == b'\r';
        }
        self.channel.write_all(&bytes[start..])?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.channel.flush()
    }
}
