//! Lazily started workers for bounded, blocking service calls. Each running
//! operation has its own reply channel. Dropping the receiver discards late
//! replies, and no new operation queues behind a busy worker.
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
};

struct Call<T> {
    run: Box<dyn FnOnce() -> T + Send>,
    reply: SyncSender<T>,
}

struct Lane<T> {
    sender: SyncSender<Call<T>>,
    busy: Arc<AtomicBool>,
}

/// One owner submits work. The workers block on their channels while idle.
pub struct Workers<T, const N: usize> {
    name: &'static str,
    stack: usize,
    lanes: Vec<Lane<T>>,
}

impl<T: Send + 'static, const N: usize> Workers<T, N> {
    pub const fn new(name: &'static str, stack: usize) -> Self {
        Self {
            name,
            stack,
            lanes: Vec::new(),
        }
    }

    /// Only the owner can submit more work. While it prepares to suspend or
    /// restart, a dropped receiver must not disguise an unfinished operation.
    pub fn is_idle(&self) -> bool {
        self.lanes
            .iter()
            .all(|lane| !lane.busy.load(Ordering::Acquire))
    }

    pub fn submit(&mut self, run: impl FnOnce() -> T + Send + 'static) -> io::Result<Receiver<T>> {
        let index = self
            .lanes
            .iter()
            .position(|lane| !lane.busy.load(Ordering::Acquire));
        let index = match index {
            Some(index) => index,
            None if self.lanes.len() == N => return Err(io::ErrorKind::WouldBlock.into()),
            None => {
                let (sender, inbox) = mpsc::sync_channel::<Call<T>>(1);
                let busy = Arc::new(AtomicBool::new(false));
                let occupied = Arc::clone(&busy);
                thread::Builder::new()
                    .name(self.name.into())
                    .stack_size(self.stack)
                    .spawn(move || {
                        while let Ok(call) = inbox.recv() {
                            let value = (call.run)();
                            occupied.store(false, Ordering::Release);
                            let _ = call.reply.send(value);
                        }
                    })?;
                self.lanes.push(Lane { sender, busy });
                self.lanes.len() - 1
            }
        };
        let lane = &self.lanes[index];
        let (reply, result) = mpsc::sync_channel(1);
        lane.busy.store(true, Ordering::Release);
        if lane
            .sender
            .try_send(Call {
                run: Box::new(run),
                reply,
            })
            .is_err()
        {
            self.lanes.swap_remove(index);
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(result)
    }
}

#[cfg(test)]
#[path = "../../tests/services/workers.rs"]
mod tests;
