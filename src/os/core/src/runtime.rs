use crate::{
    timer::{Command, Timer, View},
    touch::{Chord, ChordGesture, Gesture, Zone},
};

pub trait TimerStorage {
    type Error;

    fn load(&self) -> Result<Timer, Self::Error>;
    fn save(&mut self, timer: &Timer) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Tick,
    Touch(Gesture),
    ToggleSleep,
}

pub struct Device<S> {
    storage: S,
    timer: Option<Timer>,
    next_refresh_at_ms: Option<u64>,
    displayed: Option<View>,
}

impl<S: TimerStorage> Device<S> {
    pub fn boot(storage: S) -> Result<Self, S::Error> {
        let timer = storage.load()?;
        Ok(Self {
            storage,
            timer: Some(timer),
            next_refresh_at_ms: Some(0),
            displayed: None,
        })
    }

    pub fn is_asleep(&self) -> bool {
        self.timer.is_none()
    }

    /// Return a view only when the panel needs new content. Timestamps must share a boot-independent epoch.
    pub fn handle(&mut self, now_ms: u64, event: Event) -> Result<Option<View>, S::Error> {
        let (mut timer, command) = match (self.timer, event) {
            (Some(_), Event::ToggleSleep | Event::Touch(Gesture::Hold(Zone::Center))) => {
                self.timer = None;
                self.next_refresh_at_ms = None;
                return Ok(None);
            }
            (None, Event::Tick) => return Ok(None),
            (None, _) => (self.storage.load()?, None),
            (Some(timer), Event::Touch(gesture)) => {
                let command = match gesture {
                    Gesture::DoubleTap(Zone::Center) => match timer.view(now_ms) {
                        View::Running(_) => Command::Pause,
                        _ => Command::Start,
                    },
                    Gesture::Tap(zone) | Gesture::DoubleTap(zone) | Gesture::Hold(zone) => {
                        match zone {
                            Zone::Left => Command::Start,
                            Zone::Center => Command::Pause,
                            Zone::Right => Command::Reset,
                        }
                    }
                    Gesture::Chord(Chord::BothEnds, ChordGesture::Hold) => Command::Reset,
                    Gesture::Chord(_, _) => return self.handle(now_ms, Event::Tick),
                    Gesture::SwipeLeft
                    | Gesture::SwipeLeftTwoZones
                    | Gesture::SwipeLeftThreeZones
                    | Gesture::FlickLeft => Command::Pause,
                    Gesture::SwipeRight
                    | Gesture::SwipeRightTwoZones
                    | Gesture::SwipeRightThreeZones
                    | Gesture::FlickRight => Command::Start,
                };
                (timer, Some(command))
            }
            (Some(timer), Event::Tick) => {
                if self
                    .next_refresh_at_ms
                    .is_none_or(|refresh| now_ms < refresh)
                {
                    return Ok(None);
                }
                (timer, None)
            }
        };

        if timer.update(now_ms, command) {
            self.storage.save(&timer)?;
        }
        self.timer = Some(timer);
        self.next_refresh_at_ms = timer.next_refresh_at_ms(now_ms);

        let view = timer.view(now_ms);
        if self.displayed == Some(view) {
            return Ok(None);
        }
        self.displayed = Some(view);
        Ok(Some(view))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timer::SESSION_MS;

    #[derive(Default)]
    struct Memory {
        saved: Timer,
        fail_next_save: bool,
    }

    impl TimerStorage for Memory {
        type Error = ();

        fn load(&self) -> Result<Timer, ()> {
            Ok(self.saved)
        }

        fn save(&mut self, timer: &Timer) -> Result<(), ()> {
            if core::mem::take(&mut self.fail_next_save) {
                return Err(());
            }
            self.saved = *timer;
            Ok(())
        }
    }

    #[test]
    fn app_freezes_the_panel_in_sleep_and_catches_up_on_wake() {
        let mut device = Device::boot(Memory::default()).unwrap();
        assert_eq!(device.handle(0, Event::Tick), Ok(Some(View::Ready)));
        assert_eq!(
            device.handle(10, Event::Touch(Gesture::Tap(Zone::Left))),
            Ok(Some(View::Running(25)))
        );
        assert_eq!(device.handle(1_000, Event::Tick), Ok(None));
        assert_eq!(device.handle(2_000, Event::ToggleSleep), Ok(None));
        assert!(device.is_asleep());
        assert_eq!(device.handle(75_000, Event::Tick), Ok(None));
        assert_eq!(
            device.handle(75_001, Event::Touch(Gesture::Tap(Zone::Right))),
            Ok(Some(View::Running(24)))
        );
        assert!(!device.is_asleep());
        assert_eq!(
            device.handle(SESSION_MS + 10, Event::Tick),
            Ok(Some(View::Finished))
        );
    }

    #[test]
    fn two_and_three_zone_swipes_start_right_and_pause_left() {
        for (right, left) in [
            (Gesture::SwipeRightTwoZones, Gesture::SwipeLeftTwoZones),
            (Gesture::SwipeRightThreeZones, Gesture::SwipeLeftThreeZones),
        ] {
            let mut device = Device::boot(Memory::default()).unwrap();
            assert_eq!(
                device.handle(0, Event::Touch(right)),
                Ok(Some(View::Running(25)))
            );
            assert_eq!(
                device.handle(1_000, Event::Touch(left)),
                Ok(Some(View::Paused(25)))
            );
        }
    }

    #[test]
    fn failed_save_keeps_the_previous_state_and_allows_retry() {
        let mut device = Device::boot(Memory {
            fail_next_save: true,
            ..Memory::default()
        })
        .unwrap();
        assert_eq!(device.handle(0, Event::Tick), Ok(Some(View::Ready)));
        assert_eq!(
            device.handle(10, Event::Touch(Gesture::Tap(Zone::Left))),
            Err(())
        );
        assert_eq!(
            device.handle(20, Event::Touch(Gesture::Tap(Zone::Left))),
            Ok(Some(View::Running(25)))
        );
    }
}
