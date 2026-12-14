//! Coordinate native service workers with the guest scheduler. The OS holds
//! a pause across suspend or reboot. Otherwise workers only take the shared
//! lock to begin/end a turn or invalidate an old policy, never during I/O.
use super::{ServicePower, WakeJob};
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Default)]
struct Slot {
    next: Option<WakeJob>,
    revision: u64,
    active: usize,
}

#[derive(Default)]
pub struct ServiceWakes(Arc<Mutex<Vec<Slot>>>);

/// A capability for one built-in worker. Only the composition root allocates slots.
#[derive(Clone)]
pub struct WakeSource {
    slots: Arc<Mutex<Vec<Slot>>>,
    index: usize,
}

pub struct Turn<'a> {
    source: &'a WakeSource,
    revision: u64,
}

pub struct Paused<'a>(MutexGuard<'a, Vec<Slot>>);

impl ServiceWakes {
    pub fn register(&mut self) -> WakeSource {
        let mut slots = self.0.lock().unwrap();
        let index = slots.len();
        slots.push(Slot::default());
        WakeSource {
            slots: Arc::clone(&self.0),
            index,
        }
    }

    pub fn try_pause(&self) -> Option<Paused<'_>> {
        let slots = self.0.try_lock().ok()?;
        if slots.iter().any(|slot| slot.active != 0) {
            return None;
        }
        Some(Paused(slots))
    }
}

impl WakeSource {
    /// Each source has one worker. A policy edit can invalidate that worker's
    /// previous deadline even while the worker is finishing a transaction.
    pub fn begin(&self) -> Turn<'_> {
        let mut slots = self.slots.lock().unwrap();
        let slot = &mut slots[self.index];
        slot.active += 1;
        slot.revision = slot.revision.wrapping_add(1);
        Turn {
            source: self,
            revision: slot.revision,
        }
    }

    pub fn invalidate(&self) {
        let mut slots = self.slots.lock().unwrap();
        let slot = &mut slots[self.index];
        slot.revision = slot.revision.wrapping_add(1);
        slot.next = None;
    }
}

impl Turn<'_> {
    pub fn schedule(&self, next: Option<WakeJob>) {
        let mut slots = self.source.slots.lock().unwrap();
        let slot = &mut slots[self.source.index];
        if slot.revision == self.revision {
            slot.next = next;
        }
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.source.slots.lock().unwrap()[self.source.index].active -= 1;
    }
}

impl Paused<'_> {
    /// Native workers use wall time. The guest host translates monotonic
    /// deadlines before merging. A tie only needs one wake with the radio on.
    pub fn plan(&self, guests: ServicePower) -> ServicePower {
        ServicePower {
            next: self
                .0
                .iter()
                .filter_map(|s| s.next)
                .chain(guests.next)
                .min_by_key(|job| (job.at_ms, !job.network)),
            held: guests.held,
        }
    }
}
