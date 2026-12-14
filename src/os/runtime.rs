use crate::touch::Gesture;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    Tick,
    Touch(Gesture),
    ToggleSleep,
}
