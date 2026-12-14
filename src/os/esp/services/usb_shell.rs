//! Trusted local terminal on USB Serial/JTAG. UART0 remains dedicated to the C5.
use super::terminal::{self, OUTPUT_LIMIT};
use crate::drivers::usb::{self, Console};
use std::{
    io::{self, Read, Write},
    sync::mpsc::{self, Receiver, SyncSender},
    thread,
    time::{Duration, Instant},
};

// Move the USB reader between the board and a single worker. Allocating a
// new internal stack on every connection can fail after Wi-Fi and TLS start.
pub(in crate::os) struct Worker {
    start: SyncSender<(Console, mintley::os::password::Zeroizing<Vec<u8>>)>,
    finished: Receiver<Console>,
}

impl Worker {
    pub fn spawn() -> io::Result<Self> {
        let (start, requests) = mpsc::sync_channel(1);
        let (release, finished) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("usb-shell".into())
            .stack_size(32 * 1024)
            .spawn(move || {
                while let Ok((console, pending)) = requests.recv() {
                    let mut channel = Serial {
                        console,
                        pending: io::Cursor::new(pending),
                        budget: OUTPUT_LIMIT,
                        last_input: Instant::now(),
                    };
                    // Each connection gets a fresh cwd, history and password prompt.
                    if terminal::run(&mut channel).is_err() {
                        eprintln!("USB shell session failed");
                    }
                    println!("\nUSB shell closed");
                    if release.send(channel.console).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self { start, finished })
    }

    pub fn begin(&self, console: Console, rest: &[u8]) -> Result<(), Console> {
        // Preserve a command pasted in the same packet as the opening line.
        let pending = rest.strip_prefix(b"\n").unwrap_or(rest).to_vec();
        self.start
            .send((console, mintley::os::password::Zeroizing::new(pending)))
            .map_err(|err| err.0.0)
    }

    pub fn released(&self) -> Result<Console, mpsc::TryRecvError> {
        self.finished.try_recv()
    }
}

struct Serial {
    console: Console,
    pending: io::Cursor<mintley::os::password::Zeroizing<Vec<u8>>>,
    budget: usize,
    last_input: Instant,
}

impl terminal::Transport for Serial {
    fn stopping(&self) -> bool {
        self.last_input.elapsed() >= Duration::from_secs(1) && !usb::host_connected()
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
        self.last_input = Instant::now();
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
