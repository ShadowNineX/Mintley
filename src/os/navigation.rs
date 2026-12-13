use crate::os::touch::Zone;

const PREVIEW_DELAY_MS: u64 = 20;
const PREVIEW_WHILE_HELD_MS: u64 = 80;
const NAVIGATION_IDLE_MS: u64 = 2_500;
const KEYBOARD_IDLE_MS: u64 = 5_000;

/// Count input immediately, merge closely spaced releases and request one
/// quality pass after the user stops. Timestamps come from the touch sampler.
#[derive(Default)]
pub struct NavigationBurst {
    last_action_ms: Option<u64>,
    quiet_since_ms: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Response {
    Normal,
    Wait,
    Preview,
    Settle,
}

impl NavigationBurst {
    /// Use the destination screen so confirmations bypass preview delays.
    pub fn record(&mut self, ms: u64, navigating: bool) {
        self.last_action_ms = navigating.then_some(ms);
        self.quiet_since_ms = ms;
    }

    pub fn response(&mut self, ms: u64, touching: bool, typing: bool) -> Response {
        let Some(last) = self.last_action_ms else {
            return Response::Normal;
        };
        // A center tap can be waiting for its double-tap deadline. Delay
        // cleaning from the last contact, even before a gesture arrives.
        if touching {
            self.quiet_since_ms = ms;
        }
        let idle_ms = if typing {
            KEYBOARD_IDLE_MS
        } else {
            NAVIGATION_IDLE_MS
        };
        let elapsed = ms.saturating_sub(last);
        if elapsed < PREVIEW_DELAY_MS || (touching && elapsed < PREVIEW_WHILE_HELD_MS) {
            Response::Wait
        } else if ms.saturating_sub(self.quiet_since_ms) < idle_ms {
            Response::Preview
        } else {
            self.last_action_ms = None;
            Response::Settle
        }
    }
}

/// Input actions that Mintley's shell can route to the foreground view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NavigationInput {
    Touch(Zone),
    Sleep,
    Back,
    Connectivity,
    Move(i32),
    Group(i32),
    Page(i32),
    Vertical(i32),
    Select,
    Delete,
    Character(char),
}

impl NavigationInput {
    pub fn activates(self) -> bool {
        matches!(self, Self::Touch(Zone::Center) | Self::Select)
    }

    pub fn goes_back(self) -> bool {
        matches!(self, Self::Touch(Zone::Left) | Self::Back)
    }
}
