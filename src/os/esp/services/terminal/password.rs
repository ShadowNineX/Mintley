//! Hidden, bounded password entry shared by USB, SSH and first-login setup.
use super::super::{reboot, ssh::password};
use super::{IDLE_TIMEOUT, Transport};
use std::{
    io::{self, Write},
    sync::atomic::{Ordering, compiler_fence},
    time::Instant,
};

const MAX: usize = 96;
const MIN: usize = 15;

/// The bytes are overwritten with volatile writes on every exit path.
pub(super) struct Wipe<const N: usize>(pub(super) [u8; N]);
impl<const N: usize> Wipe<N> {
    pub(super) fn new() -> Self {
        Self([0; N])
    }
    pub(super) fn clear(&mut self) {
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
        compiler_fence(Ordering::SeqCst);
    }
}
impl<const N: usize> Drop for Wipe<N> {
    fn drop(&mut self) {
        self.clear();
    }
}

struct Secret {
    bytes: Wipe<MAX>,
    len: usize,
}
impl Secret {
    fn new() -> Self {
        Self {
            bytes: Wipe::new(),
            len: 0,
        }
    }
    fn clear(&mut self) {
        self.bytes.clear();
        self.len = 0;
    }
    fn get(&self) -> &[u8] {
        &self.bytes.0[..self.len]
    }
}

#[derive(Clone, Copy)]
enum Phase {
    Current,
    New,
    Confirm,
}
pub(super) enum ResultState {
    Waiting,
    Changed,
    Cancelled,
}
pub(super) struct Change {
    generation: u32,
    setup: bool,
    phase: Phase,
    input: Secret,
    candidate: Secret,
}
impl Change {
    pub(super) fn begin(channel: &mut impl Write, setup: bool) -> io::Result<Self> {
        let generation = password::generation();
        let current = !setup && password::has_password();
        channel.write_all(if current {
            b"Current password: "
        } else {
            b"New password (15-96 printable ASCII bytes): "
        })?;
        Ok(Self {
            generation,
            setup,
            phase: if current { Phase::Current } else { Phase::New },
            input: Secret::new(),
            candidate: Secret::new(),
        })
    }
    /// No character is echoed; invalid input, overflow, Ctrl-C and EOF cancel.
    pub(super) fn feed(&mut self, byte: u8, channel: &mut impl Write) -> io::Result<ResultState> {
        match byte {
            b'\r' | b'\n' => {
                channel.write_all(b"\r\n")?;
                match self.phase {
                    Phase::Current => {
                        let valid = password::verify(self.input.get());
                        self.input.clear();
                        if !valid {
                            channel.write_all(b"Password not changed.\r\n")?;
                            return Ok(ResultState::Cancelled);
                        }
                        self.phase = Phase::New;
                        channel.write_all(b"New password (15-96 printable ASCII bytes): ")?;
                    }
                    Phase::New => {
                        if !(MIN..=MAX).contains(&self.input.len) {
                            channel.write_all(b"Password not changed.\r\n")?;
                            return Ok(ResultState::Cancelled);
                        }
                        std::mem::swap(&mut self.input, &mut self.candidate);
                        self.input.clear();
                        self.phase = Phase::Confirm;
                        channel.write_all(b"Confirm new password: ")?;
                    }
                    Phase::Confirm => {
                        // Compare all positions, including length, without an early mismatch exit.
                        let mut diff = self.input.len ^ self.candidate.len;
                        for i in 0..MAX {
                            diff |= usize::from(self.input.bytes.0[i] ^ self.candidate.bytes.0[i]);
                        }
                        self.input.clear();
                        if diff != 0 {
                            channel.write_all(b"Password not changed.\r\n")?;
                            return Ok(ResultState::Cancelled);
                        }
                        let changed =
                            password::change(self.candidate.get(), self.generation, self.setup);
                        self.candidate.clear();
                        if changed.is_err() {
                            channel.write_all(b"Password not changed.\r\n")?;
                            return Ok(ResultState::Cancelled);
                        }
                        channel.write_all(b"Password changed.\r\n")?;
                        return Ok(ResultState::Changed);
                    }
                }
                Ok(ResultState::Waiting)
            }
            8 | 127 => {
                if self.input.len > 0 {
                    self.input.len -= 1;
                    unsafe { std::ptr::write_volatile(&mut self.input.bytes.0[self.input.len], 0) };
                }
                Ok(ResultState::Waiting)
            }
            b' '..=b'~' if self.input.len < MAX => {
                self.input.bytes.0[self.input.len] = byte;
                self.input.len += 1;
                Ok(ResultState::Waiting)
            }
            _ => {
                channel.write_all(b"\r\nPassword not changed.\r\n")?;
                Ok(ResultState::Cancelled)
            }
        }
    }
}

/// First-login setup never enters the normal shell, even after success.
pub(in crate::os::services) fn run_setup(channel: &mut impl Transport) -> io::Result<i32> {
    let mut change = Change::begin(channel, true)?;
    let mut input = Wipe::<128>::new();
    let mut after_cr = false;
    let mut deadline = Instant::now() + IDLE_TIMEOUT;
    while !channel.stopping() && reboot::pending().is_none() && Instant::now() < deadline {
        channel.flush()?;
        input.clear();
        let count = match channel.read(&mut input.0) {
            Ok(0) => break,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => break,
            Err(error) => return Err(error),
        };
        deadline = Instant::now() + IDLE_TIMEOUT;
        for &byte in &input.0[..count] {
            if byte == b'\n' && after_cr {
                after_cr = false;
                continue;
            }
            after_cr = byte == b'\r';
            match change.feed(byte, channel)? {
                ResultState::Waiting => (),
                ResultState::Changed => {
                    channel.write_all(b"Reconnect with the new password.\r\n")?;
                    channel.flush()?;
                    return Ok(0);
                }
                ResultState::Cancelled => return Ok(1),
            }
        }
    }
    Ok(1)
}
