use mintley_api::native::touch::{Chord, ChordGesture, Gesture, Zone};
#[cfg(feature = "ui")]
use mintley_api::native::{
    apps::AppId,
    builtin::{BuiltinAction, BuiltinApp, BuiltinReport, BuiltinView},
    navigation::NavigationInput,
};

pub use mintley_api::native::focus::{SESSION_MINUTES, View};

const MINUTE_MS: u64 = 60_000;
pub const SESSION_MS: u64 = SESSION_MINUTES as u64 * MINUTE_MS;
pub const SNAPSHOT_LEN: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Start,
    Pause,
    Reset,
}

pub trait TimerStorage {
    type Error;

    fn load(&self) -> Result<Timer, Self::Error>;
    fn save(&mut self, timer: &Timer) -> Result<(), Self::Error>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Ready,
    Running { deadline_ms: u64 },
    Paused { remaining_ms: u64 },
    Finished,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Timer(State);

impl Default for Timer {
    fn default() -> Self {
        Self(State::Ready)
    }
}

impl Timer {
    pub fn command_for(&self, now_ms: u64, gesture: Gesture) -> Option<Command> {
        Some(match gesture {
            Gesture::DoubleTap(Zone::Center) => match self.view(now_ms) {
                View::Running(_) => Command::Pause,
                _ => Command::Start,
            },
            Gesture::Tap(zone) | Gesture::DoubleTap(zone) | Gesture::Hold(zone) => match zone {
                Zone::Left => Command::Start,
                Zone::Center => Command::Pause,
                Zone::Right => Command::Reset,
            },
            Gesture::Chord(Chord::BothEnds, ChordGesture::Hold) => Command::Reset,
            Gesture::Chord(_, _) => return None,
            Gesture::SwipeLeft
            | Gesture::SwipeLeftTwoZones
            | Gesture::SwipeLeftThreeZones
            | Gesture::FlickLeft => Command::Pause,
            Gesture::SwipeRight
            | Gesture::SwipeRightTwoZones
            | Gesture::SwipeRightThreeZones
            | Gesture::FlickRight => Command::Start,
        })
    }

    /// Use the same time origin across boots so a saved deadline remains meaningful.
    pub fn update(&mut self, now_ms: u64, command: Option<Command>) -> bool {
        let previous = self.0;
        if matches!(self.0, State::Running { deadline_ms } if deadline_ms <= now_ms) {
            self.0 = State::Finished;
        }

        self.0 = match (self.0, command) {
            (_, Some(Command::Reset)) => State::Ready,
            (State::Ready | State::Finished, Some(Command::Start)) => State::Running {
                deadline_ms: now_ms.saturating_add(SESSION_MS),
            },
            (State::Paused { remaining_ms }, Some(Command::Start)) => State::Running {
                deadline_ms: now_ms.saturating_add(remaining_ms),
            },
            (State::Running { deadline_ms }, Some(Command::Pause)) => State::Paused {
                remaining_ms: (deadline_ms - now_ms).min(SESSION_MS),
            },
            (state, _) => state,
        };

        self.0 != previous
    }

    pub fn view(&self, now_ms: u64) -> View {
        match self.0 {
            State::Ready => View::Ready,
            State::Running { deadline_ms } if deadline_ms <= now_ms => View::Finished,
            State::Running { deadline_ms } => View::Running(minutes_left(deadline_ms - now_ms)),
            State::Paused { remaining_ms } => View::Paused(minutes_left(remaining_ms)),
            State::Finished => View::Finished,
        }
    }

    /// The next instant at which the minute display or completion status changes.
    pub fn next_refresh_at_ms(&self, now_ms: u64) -> Option<u64> {
        let (State::Running { deadline_ms }, View::Running(minutes)) = (self.0, self.view(now_ms))
        else {
            return None;
        };
        Some(deadline_ms - u64::from(minutes - 1) * MINUTE_MS)
    }

    /// Version, state tag, and a little-endian millisecond value.
    pub fn snapshot(&self) -> [u8; SNAPSHOT_LEN] {
        let (tag, value) = match self.0 {
            State::Ready => (0, 0),
            State::Running { deadline_ms } => (1, deadline_ms),
            State::Paused { remaining_ms } => (2, remaining_ms),
            State::Finished => (3, 0),
        };
        let mut bytes = [1, tag, 0, 0, 0, 0, 0, 0, 0, 0];
        bytes[2..].copy_from_slice(&value.to_le_bytes());
        bytes
    }

    pub fn from_snapshot(bytes: &[u8]) -> Option<Self> {
        let &[1, tag, value @ ..] = <&[u8; SNAPSHOT_LEN]>::try_from(bytes).ok()? else {
            return None;
        };
        let value = u64::from_le_bytes(value);
        let state = match (tag, value) {
            (0, 0) => State::Ready,
            (1, 1..) => State::Running { deadline_ms: value },
            (2, 1..=SESSION_MS) => State::Paused {
                remaining_ms: value,
            },
            (3, 0) => State::Finished,
            _ => return None,
        };
        Some(Self(state))
    }
}

fn minutes_left(remaining_ms: u64) -> u8 {
    remaining_ms.min(SESSION_MS).div_ceil(MINUTE_MS) as u8
}

#[cfg(feature = "ui")]
#[derive(Default)]
pub struct App {
    snapshot: View,
}

#[cfg(feature = "ui")]
impl BuiltinApp for App {
    fn id(&self) -> AppId {
        AppId::FocusTimer
    }

    fn title(&self) -> &str {
        AppId::FocusTimer.title()
    }

    fn input(&mut self, input: NavigationInput) -> BuiltinAction {
        match input {
            NavigationInput::Touch(zone) => BuiltinAction::DeviceTouch(Gesture::Tap(zone)),
            _ => BuiltinAction::None,
        }
    }

    fn gesture(&mut self, gesture: Gesture) -> Option<BuiltinAction> {
        Some(match gesture {
            Gesture::DoubleTap(Zone::Right) => BuiltinAction::Close,
            gesture => BuiltinAction::DeviceTouch(gesture),
        })
    }

    fn report(&mut self, report: BuiltinReport<'_>) -> bool {
        if let BuiltinReport::Focus(snapshot) = report
            && self.snapshot != snapshot
        {
            self.snapshot = snapshot;
            return true;
        }
        false
    }

    fn view(&self, _back: &'static str) -> BuiltinView<'_> {
        BuiltinView::Focus(self.snapshot)
    }
}

#[cfg(test)]
#[path = "../../tests/apps/focus.rs"]
mod tests;
