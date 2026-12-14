use super::{Iqs323, SLIDER_WIDTH, SNAPSHOT_LEN};
use crate::os::touch::{Contact, Gesture, GestureRecognizer};

/// Feed real snapshots, or advance pending holds/taps between RDY edges.
/// A missing sample is never interpreted as a release.
pub struct TouchStream {
    sensor: Iqs323,
    gestures: GestureRecognizer,
    contact: Contact,
    suppress: bool,
}

impl Default for TouchStream {
    fn default() -> Self {
        Self {
            sensor: Iqs323::default(),
            gestures: GestureRecognizer::new(SLIDER_WIDTH),
            contact: Contact::Up,
            suppress: false,
        }
    }
}

impl TouchStream {
    pub fn take_step(&mut self, typing: bool) -> Option<Gesture> {
        self.gestures.take_step(typing)
    }

    pub fn idle(&self) -> bool {
        !self.suppress && self.contact == Contact::Up
    }

    /// Forget pending taps. An idle sensor might not send another release
    /// snapshot, so only suppress an actual contact that spans the redraw.
    pub fn after_confirmation_draw(&mut self) {
        if self.idle() {
            *self = Self::default();
        } else {
            self.wait_for_release();
        }
    }

    /// The touch that wakes the board must not also select an action.
    pub fn wait_for_release(&mut self) {
        *self = Self {
            suppress: true,
            ..Self::default()
        };
    }

    pub fn sample(&mut self, now: u64, sample: Option<[u8; SNAPSHOT_LEN]>) -> [Option<Gesture>; 2] {
        if let Some(snapshot) = sample {
            self.contact = self.sensor.contact(now, snapshot);
            if self.contact == Contact::Cancel {
                self.wait_for_release();
            } else if self.suppress && self.contact == Contact::Up {
                *self = Self::default();
            }
        }
        if self.suppress {
            [None, None]
        } else {
            self.gestures.sample(now, self.contact)
        }
    }
}
