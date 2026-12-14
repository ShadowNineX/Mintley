//! Touchbar input values shared by the shell, built-ins and gesture recognizer.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum Zone {
    Left,
    Center,
    Right,
}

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

    pub const fn includes(self, other: Self) -> bool {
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

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Gesture {
    Tap(Zone),
    DoubleTap(Zone),
    Hold(Zone),
    Chord(Chord, ChordGesture),
    SwipeLeft,
    SwipeRight,
    SwipeLeftTwoZones,
    SwipeRightTwoZones,
    SwipeLeftThreeZones,
    SwipeRightThreeZones,
    FlickLeft,
    FlickRight,
}

impl Zone {
    pub const ALL: [Self; 3] = [Self::Left, Self::Center, Self::Right];

    pub fn at(x: u32, width: u32) -> Option<Self> {
        if x >= width {
            return None;
        }
        Some(Self::ALL[(u64::from(x) * 3 / u64::from(width)) as usize])
    }
}
