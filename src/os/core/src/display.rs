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
mod tests {
    use super::*;

    #[test]
    fn rotation_reorients_the_image_without_changing_its_data() {
        let bitmap = Bitmap::from_gray4(2, 3, &[0x21, 0x43, 0x65]).unwrap();
        let expected = [
            ((2, 3), [1, 2, 3, 4, 5, 6]),
            ((3, 2), [5, 3, 1, 6, 4, 2]),
            ((2, 3), [6, 5, 4, 3, 2, 1]),
            ((3, 2), [2, 4, 6, 1, 3, 5]),
        ];
        for (rotation, (size, values)) in Rotation::ALL.into_iter().zip(expected) {
            let rotated = bitmap.rotated(rotation);
            assert_eq!(rotated.size(), size);
            for (index, expected) in values.into_iter().enumerate() {
                assert_eq!(
                    rotated.gray(index as u32 % size.0, index as u32 / size.0),
                    expected
                );
            }
        }
    }
}
