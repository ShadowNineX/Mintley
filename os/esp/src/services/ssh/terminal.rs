use std::{
    ffi::CStr,
    io::{self, Read, Write},
    time::Instant,
};

use super::Session;
use super::{
    apps,
    transport::{COMMAND_LIMIT, Channel, IDLE_TIMEOUT, stopping},
};

const PROMPT: &[u8] = b"mintley> ";

pub(super) fn run(channel: &mut Channel<'_>) -> io::Result<i32> {
    let mut shell = Session::open().ok_or_else(|| io::Error::other("Could not start shell"))?;
    let mut command = [0; COMMAND_LIMIT];
    let mut size = 0;
    let mut overflow = false;
    let mut after_cr = false;
    let mut escape = Escape::None;
    let mut deadline = Instant::now() + IDLE_TIMEOUT;
    channel.write_all(PROMPT)?;

    let mut input = [0; 128];
    while !stopping() && Instant::now() < deadline {
        let count = match channel.read(&mut input) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) => return Err(error),
        };
        deadline = Instant::now() + IDLE_TIMEOUT;
        for &byte in &input[..count] {
            if byte == b'\n' && after_cr {
                after_cr = false;
                continue;
            }
            after_cr = byte == b'\r';
            if matches!(byte, b'\r' | b'\n' | 3) {
                channel.reset_budget();
                if byte == 3 {
                    channel.write_all(b"^C\r\n")?;
                } else {
                    channel.write_all(b"\r\n")?;
                    if overflow {
                        channel.write_all(b"Command too long\r\n")?;
                    } else if size > 0 {
                        command[size] = 0;
                        let line = CStr::from_bytes_with_nul(&command[..=size])
                            .map_err(io::Error::other)?;
                        if line == c"exit" {
                            return Ok(0);
                        }
                        shell.run(
                            line,
                            &mut TerminalWriter {
                                channel,
                                after_cr: false,
                            },
                            apps,
                        );
                    }
                }
                size = 0;
                overflow = false;
                escape = Escape::None;
                channel.reset_budget();
                channel.write_all(PROMPT)?;
            } else if byte == 4 && size == 0 && !overflow {
                return Ok(0);
            } else if !escape.consume(byte) && !overflow {
                match byte {
                    8 | 127 if size > 0 => {
                        size -= 1;
                        channel.write_all(b"\x08 \x08")?;
                    }
                    b' '..=b'~' if size + 1 == COMMAND_LIMIT => overflow = true,
                    b' '..=b'~' => {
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

#[derive(Clone, Copy)]
enum Escape {
    None,
    Prefix,
    Sequence,
}

impl Escape {
    fn consume(&mut self, byte: u8) -> bool {
        *self = match (*self, byte) {
            (_, 27) => Self::Prefix,
            (Self::Prefix, b'[' | b'O') => Self::Sequence,
            (Self::Sequence, 0..=0x3f) => Self::Sequence,
            (Self::None, _) => return false,
            _ => Self::None,
        };
        true
    }
}

struct TerminalWriter<'a, 'connection> {
    channel: &'a mut Channel<'connection>,
    after_cr: bool,
}

impl Write for TerminalWriter<'_, '_> {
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
