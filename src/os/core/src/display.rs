//! Read-only image content accepted by the compositor.

/// Read-only packed grayscale pixels submitted to the OS compositor.
#[derive(Clone, Copy)]
pub struct Bitmap<'a> {
    width: u32,
    height: u32,
    packed: &'a [u8],
    rotation: Rotation,
}

impl<'a> Bitmap<'a> {
    pub fn from_gray4(width: u32, height: u32, packed: &'a [u8]) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let pixels = (width as usize).checked_mul(height as usize)?;
        (packed.len() == pixels.div_ceil(2)).then_some(Self {
            width,
            height,
            packed,
            rotation: Rotation::None,
        })
    }

    pub const fn size(self) -> (u32, u32) {
        match self.rotation {
            Rotation::None | Rotation::HalfTurn => (self.width, self.height),
            Rotation::Clockwise | Rotation::Counterclockwise => (self.height, self.width),
        }
    }

    pub const fn rotated(mut self, rotation: Rotation) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn gray(self, x: u32, y: u32) -> u8 {
        let (x, y) = match self.rotation {
            Rotation::None => (x, y),
            Rotation::Clockwise => (y, self.height - 1 - x),
            Rotation::HalfTurn => (self.width - 1 - x, self.height - 1 - y),
            Rotation::Counterclockwise => (self.width - 1 - y, x),
        };
        let index = y as usize * self.width as usize + x as usize;
        (self.packed[index / 2] >> ((index % 2) * 4)) & 0xf
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum Rotation {
    #[default]
    None,
    Clockwise,
    HalfTurn,
    Counterclockwise,
}

impl Rotation {
    pub const ALL: [Self; 4] = [
        Self::None,
        Self::Clockwise,
        Self::HalfTurn,
        Self::Counterclockwise,
    ];

    pub const fn degrees(self) -> u16 {
        self as u16 * 90
    }

    pub fn from_degrees(value: u16) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|rotation| rotation.degrees() == value)
    }
}

#[cfg(test)]
#[path = "../../../../tests/os/core/display.rs"]
mod tests;
