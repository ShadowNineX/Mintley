//! Trusted local terminal on USB Serial/JTAG. UART0 remains dedicated to the C5.
use super::terminal::{self, OUTPUT_LIMIT};
use crate::drivers::usb::Console;
use std::{
    io::{self, Read, Write},
    thread::{self, JoinHandle},
    time::Duration,
};

pub(in crate::os) fn start(rest: &[u8]) -> io::Result<JoinHandle<()>> {
    // Preserve a command pasted in the same USB packet as the opening line.
    let pending = io::Cursor::new(rest.strip_prefix(b"\n").unwrap_or(rest).to_vec());
    thread::Builder::new()
        .name("usb-shell".into())
        .stack_size(32 * 1024)
        .spawn(move || {
            let Ok(console) = Console::open() else {
                println!("USB console unavailable");
                return;
            };
            let mut channel = Serial {
                console,
                pending,
                budget: OUTPUT_LIMIT,
            };
            let _ = terminal::run(&mut channel);
            println!("\nUSB shell closed");
        })
}

struct Serial {
    console: Console,
    pending: io::Cursor<Vec<u8>>,
    budget: usize,
}

impl terminal::Transport for Serial {
    fn stopping(&self) -> bool {
        false
    }

    fn reset_budget(&mut self) {
        self.budget = OUTPUT_LIMIT;
    }
}

impl Read for Serial {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let buffered = self.pending.read(buf)?;
        if buffered != 0 {
            return Ok(buffered);
        }
        let count = self.console.read(buf);
        if count == 0 {
            thread::sleep(Duration::from_millis(10));
            return Err(io::ErrorKind::WouldBlock.into());
        }
        Ok(count)
    }
}

impl Write for Serial {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.budget {
            return Err(io::Error::other("USB output limit"));
        }
        let count = self.console.write(buf)?;
        self.budget -= count;
        Ok(count)
    }

    fn flush(&mut self) -> io::Result<()> {
        // Each write was submitted directly to the USB driver's TX ring.
        Ok(())
    }
}
