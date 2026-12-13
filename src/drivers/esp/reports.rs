//! Bound the work queued by asynchronous radio and application callbacks.
//! Catalogs and display images use separate paths so they cannot flood this queue.
use std::{collections::VecDeque, sync::Mutex};

static PENDING: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
const LIMIT: usize = 128;

pub fn send(line: String) {
    let mut pending = PENDING.lock().unwrap();
    if pending.len() == LIMIT {
        pending.pop_front();
    }
    pending.push_back(line);
}

pub fn drain() -> VecDeque<String> {
    std::mem::take(&mut *PENDING.lock().unwrap())
}
