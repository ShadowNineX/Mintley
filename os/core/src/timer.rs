const MINUTE_MS: u64 = 60_000;
pub const SESSION_MINUTES: u8 = 25;
pub const SESSION_MS: u64 = SESSION_MINUTES as u64 * MINUTE_MS;
pub const SNAPSHOT_LEN: usize = 10;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Start,
    Pause,
    Reset,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum View {
    #[default]
    Ready,
    Running(u8),
    Paused(u8),
    Finished,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_pause_resume_and_reset() {
        let mut timer = Timer::default();
        assert_eq!(timer.view(0), View::Ready);
        assert!(!timer.update(0, Some(Command::Pause)));
        assert!(timer.update(1_000, Some(Command::Start)));
        assert!(!timer.update(5_000, Some(Command::Start)));
        assert_eq!(timer.view(61_000), View::Running(24));
        assert!(timer.update(62_234, Some(Command::Pause)));
        assert_eq!(timer.view(SESSION_MS * 10), View::Paused(24));
        assert!(!timer.update(SESSION_MS * 10, Some(Command::Pause)));
        assert!(timer.update(100_000, Some(Command::Start)));
        assert_eq!(timer.next_refresh_at_ms(100_000), Some(158_766));
        assert!(timer.update(200_000, Some(Command::Reset)));
        assert_eq!(timer.view(200_000), View::Ready);
        assert!(!timer.update(200_000, Some(Command::Reset)));
    }

    #[test]
    fn refresh_changes_on_minute_boundaries_and_completion() {
        let mut timer = Timer::default();
        timer.update(10, Some(Command::Start));
        assert_eq!(timer.view(1_010), timer.view(10));
        assert_eq!(timer.next_refresh_at_ms(1_010), Some(60_010));
        assert_eq!(timer.view(60_009), View::Running(25));
        assert_eq!(timer.view(60_010), View::Running(24));
        assert_eq!(timer.view(SESSION_MS + 9), View::Running(1));
        assert_eq!(
            timer.next_refresh_at_ms(SESSION_MS + 9),
            Some(SESSION_MS + 10)
        );
        assert!(timer.update(SESSION_MS + 10, Some(Command::Pause)));
        assert_eq!(timer.view(SESSION_MS + 10), View::Finished);
        assert_eq!(timer.next_refresh_at_ms(SESSION_MS + 10), None);
        assert!(timer.update(SESSION_MS + 10, Some(Command::Start)));
        assert_eq!(timer.view(SESSION_MS + 10), View::Running(25));
    }

    #[test]
    fn snapshots_round_trip_every_state() {
        let mut timer = Timer::default();
        for (now, command) in [
            (0, None),
            (0, Some(Command::Start)),
            (12_345, Some(Command::Pause)),
            (100_000, Some(Command::Start)),
            (SESSION_MS * 2, None),
        ] {
            timer.update(now, command);
            assert_eq!(Timer::from_snapshot(&timer.snapshot()), Some(timer));
        }
    }

    #[test]
    fn malformed_snapshots_are_rejected() {
        let ready = Timer::default().snapshot();
        assert_eq!(Timer::from_snapshot(&ready[..9]), None);
        for (index, bad_byte) in [(0, 2), (1, 1), (1, 2), (1, 9), (2, 1)] {
            let mut corrupted = ready;
            corrupted[index] = bad_byte;
            assert_eq!(Timer::from_snapshot(&corrupted), None);
        }
    }
}
