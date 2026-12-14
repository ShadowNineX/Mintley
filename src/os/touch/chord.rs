use super::{Chord, ChordGesture, Gesture, Zone};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum Target {
    Zone(Zone),
    Chord(Chord),
}

impl Target {
    pub(super) fn tap(self) -> Gesture {
        match self {
            Self::Zone(zone) => Gesture::Tap(zone),
            Self::Chord(chord) => Gesture::Chord(chord, ChordGesture::Tap),
        }
    }

    pub(super) fn double_tap(self) -> Gesture {
        match self {
            Self::Zone(zone) => Gesture::DoubleTap(zone),
            Self::Chord(chord) => Gesture::Chord(chord, ChordGesture::DoubleTap),
        }
    }
}
