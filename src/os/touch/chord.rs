use super::{Gesture, Zone};

/// Zones that are down together. Discriminants match the left-to-right zone mask.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Chord {
    LeftCenter = 0b011,
    CenterRight = 0b110,
    BothEnds = 0b101,
    All = 0b111,
}

impl Chord {
    pub const ALL: [Self; 4] = [
        Self::LeftCenter,
        Self::CenterRight,
        Self::BothEnds,
        Self::All,
    ];

    pub const fn from_mask(mask: u8) -> Option<Self> {
        match mask {
            0b011 => Some(Self::LeftCenter),
            0b110 => Some(Self::CenterRight),
            0b101 => Some(Self::BothEnds),
            0b111 => Some(Self::All),
            _ => None,
        }
    }

    pub(super) const fn includes(self, other: Self) -> bool {
        self as u8 & other as u8 == other as u8
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChordGesture {
    Tap,
    DoubleTap,
    Hold,
}

impl ChordGesture {
    pub const ALL: [Self; 3] = [Self::Tap, Self::DoubleTap, Self::Hold];
}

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
