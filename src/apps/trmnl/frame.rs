use std::io::{self, Cursor};

use embedded_graphics::{pixelcolor::Rgb888, prelude::*};
use mintley_api::native::display::Bitmap;
use png::{Decoder, Limits, Transformations};
use tinybmp::Bmp;

use crate::trmnl::MAX_IMAGE_BYTES;

// Limit decoded allocation independently of the display driver. Either axis
// may be the long edge of a rotated slide.
const MAX_IMAGE_EDGE: u32 = 1_872;
const MAX_IMAGE_PIXELS: u64 = 1_872 * 1_404;

pub struct Frame {
    size: Size,
    packed: Vec<u8>,
}

impl Frame {
    pub fn decode(data: &[u8]) -> io::Result<Self> {
        if data.len() > MAX_IMAGE_BYTES {
            return Err(invalid_frame());
        }
        if data.starts_with(b"BM") {
            return Self::decode_bmp(data);
        }
        Self::decode_png(data)
    }

    fn new(size: Size) -> io::Result<Self> {
        if size.width == 0
            || size.height == 0
            || size.width > MAX_IMAGE_EDGE
            || size.height > MAX_IMAGE_EDGE
            || u64::from(size.width) * u64::from(size.height) > MAX_IMAGE_PIXELS
        {
            return Err(invalid_frame());
        }
        let len = (size.width as usize * size.height as usize).div_ceil(2);
        let mut packed = Vec::new();
        packed.try_reserve_exact(len)?;
        packed.resize(len, 0xff);
        Ok(Self { size, packed })
    }

    fn decode_png(data: &[u8]) -> io::Result<Self> {
        let mut decoder = Decoder::new_with_limits(
            Cursor::new(data),
            Limits {
                bytes: 2 * 1024 * 1024,
            },
        );
        decoder.set_transformations(Transformations::EXPAND | Transformations::STRIP_16);
        decoder.set_ignore_text_chunk(true);
        let header = decoder.read_header_info()?;
        if header.interlaced {
            return Err(invalid_frame());
        }
        let size = Size::new(header.width, header.height);
        let mut frame = Self::new(size)?;
        let mut reader = decoder.read_info()?;
        let (color, _) = reader.output_color_type();
        for y in 0..size.height as usize {
            let row = reader.next_row()?.ok_or_else(invalid_frame)?;
            let values = row.data().chunks_exact(color.samples());
            if values.len() != size.width as usize {
                return Err(invalid_frame());
            }
            for (x, pixel) in values.enumerate() {
                let gray = match pixel {
                    [luma] => *luma,
                    [luma, alpha] => on_white(*luma, *alpha),
                    [red, green, blue] => luminance(*red, *green, *blue),
                    [red, green, blue, alpha] => on_white(luminance(*red, *green, *blue), *alpha),
                    _ => return Err(invalid_frame()),
                };
                frame.put(y * size.width as usize + x, gray);
            }
        }
        reader.finish()?;
        Ok(frame)
    }

    fn decode_bmp(data: &[u8]) -> io::Result<Self> {
        let bmp = Bmp::<Rgb888>::from_slice(data).map_err(|_| invalid_frame())?;
        let size = bmp.size();
        let mut frame = Self::new(size)?;
        let mut len = 0;
        for Pixel(point, color) in bmp.pixels() {
            let x = point.x as u32;
            let y = point.y as u32;
            if x >= size.width || y >= size.height {
                return Err(invalid_frame());
            }
            frame.put(
                (y * size.width + x) as usize,
                luminance(color.r(), color.g(), color.b()),
            );
            len += 1;
        }
        if len != size.width * size.height {
            return Err(invalid_frame());
        }
        Ok(frame)
    }

    fn put(&mut self, index: usize, gray: u8) {
        let shift = (index % 2) * 4;
        let packed = &mut self.packed[index / 2];
        *packed = (*packed & !(0xf << shift)) | ((gray >> 4) << shift);
    }

    pub fn bitmap(&self) -> Bitmap<'_> {
        Bitmap::from_gray4(self.size.width, self.size.height, &self.packed).unwrap()
    }
}

fn invalid_frame() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        "invalid or unsupported TRMNL image",
    )
}

fn luminance(r: u8, g: u8, b: u8) -> u8 {
    ((77 * u16::from(r) + 150 * u16::from(g) + 29 * u16::from(b) + 128) >> 8) as u8
}

fn on_white(gray: u8, opacity: u8) -> u8 {
    let opacity = u16::from(opacity);
    ((u16::from(gray) * opacity + 255 * (255 - opacity) + 127) / 255) as u8
}

#[cfg(test)]
#[path = "../../../tests/apps/trmnl/frame.rs"]
mod tests;
