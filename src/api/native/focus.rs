//! The snapshot published by the Focus timer for a screen or Home widget.

pub const SESSION_MINUTES: u8 = 25;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum View {
    #[default]
    Ready,
    Running(u8),
    Paused(u8),
    Finished,
}
