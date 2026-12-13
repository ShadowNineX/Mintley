use crate::os::{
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

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn next_refresh_at_ms(&self) -> Option<u64> {
        self.next_refresh_at_ms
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
#[path = "../../tests/os/core/runtime.rs"]
mod tests;
