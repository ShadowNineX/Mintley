//! Keep the IQS323 serviced during blocking e-paper transfers. Only the UI
//! task dispatches actions. Its lock is released before rendering or I/O.
use crate::drivers::iqs323::Sensor;
use mintley::{drivers::iqs323::TouchStream, os::touch::Gesture};
use std::{
    io,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const LIMIT: usize = 32;

pub(super) struct Reader {
    pub sensor: Sensor,
    pub stream: TouchStream,
    pub navigating: bool,
    pub typing: bool,
    pub events: Vec<(u64, Gesture)>,
}

impl Reader {
    pub fn start(sensor: Sensor, start: Instant) -> io::Result<Arc<Mutex<Self>>> {
        let input = Arc::new(Mutex::new(Self {
            sensor,
            stream: TouchStream::default(),
            navigating: true,
            typing: false,
            events: Vec::with_capacity(LIMIT),
        }));
        let owner = Arc::downgrade(&input);
        thread::Builder::new()
            .name("touch".into())
            .stack_size(8192)
            .spawn(move || {
                while let Some(input) = owner.upgrade() {
                    let delay = {
                        let mut reader = input.lock().unwrap();
                        reader.poll(start)
                    };
                    drop(input);
                    thread::sleep(delay);
                }
            })?;
        Ok(input)
    }

    fn poll(&mut self, start: Instant) -> Duration {
        let sample = match self.sensor.poll() {
            Ok(sample) => sample,
            Err(error) => {
                self.stream.wait_for_release();
                eprintln!("Touch input unavailable ({error})");
                return Duration::from_millis(250);
            }
        };
        let ms = start.elapsed().as_millis() as u64;
        let gestures = self.stream.sample(ms, sample);
        let step = self
            .navigating
            .then(|| self.stream.take_step(self.typing))
            .flatten();
        for gesture in gestures.into_iter().flatten().chain(step) {
            if self.events.len() == LIMIT {
                // A stalled UI must never replay a truncated series of
                // navigation steps followed by an unintended activation.
                self.events.clear();
                self.stream.wait_for_release();
                break;
            }
            self.events.push((ms, gesture));
        }
        Duration::from_millis(10)
    }
}
