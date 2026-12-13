use std::convert::Infallible;

use embedded_graphics::{
    pixelcolor::{Gray4, GrayColor},
    prelude::*,
    primitives::Rectangle,
};
use mintley_core::touch::Zone;
use mintley_drivers::display::{HEIGHT, WIDTH};

pub const FRAME_HEIGHT: u32 = HEIGHT + 96;

pub struct Framebuffer(Vec<u32>);

impl Framebuffer {
    pub fn new() -> Self {
        let mut frame = Self(vec![0; (WIDTH * FRAME_HEIGHT) as usize]);
        frame.paint(0, HEIGHT, WIDTH, FRAME_HEIGHT - HEIGHT, Gray4::new(2));
        for zone in Zone::ALL {
            let start = zone as u32 * (WIDTH / 3);
            if zone != Zone::Left {
                frame.paint(start, HEIGHT + 16, 2, 64, Gray4::new(6));
            }
            frame.paint(start + WIDTH / 6 - 24, HEIGHT + 45, 48, 6, Gray4::new(10));
        }
        frame
    }

    pub fn pixels(&self) -> &[u32] {
        &self.0
    }

    fn paint(&mut self, x: u32, y: u32, width: u32, height: u32, color: Gray4) {
        let pixel = gray_rgb(color);
        for row in y..y + height {
            let start = (row * WIDTH + x) as usize;
            self.0[start..start + width as usize].fill(pixel);
        }
    }
}

impl OriginDimensions for Framebuffer {
    fn size(&self) -> Size {
        Size::new(WIDTH, HEIGHT)
    }
}

impl DrawTarget for Framebuffer {
    type Color = Gray4;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Self::Error>
    where
        I: IntoIterator<Item = Pixel<Self::Color>>,
    {
        for Pixel(point, color) in pixels {
            let (x, y) = (point.x as u32, point.y as u32);
            if x < WIDTH && y < HEIGHT {
                self.0[(y * WIDTH + x) as usize] = gray_rgb(color);
            }
        }
        Ok(())
    }

    fn fill_solid(&mut self, area: &Rectangle, color: Self::Color) -> Result<(), Self::Error> {
        let clipped = area.intersection(&self.bounding_box());
        self.paint(
            clipped.top_left.x as u32,
            clipped.top_left.y as u32,
            clipped.size.width,
            clipped.size.height,
            color,
        );
        Ok(())
    }
}

fn gray_rgb(color: Gray4) -> u32 {
    u32::from(color.luma()) * 0x11_11_11
}

pub fn position_at((x, y): (f32, f32), (width, height): (usize, usize)) -> Option<(f32, f32)> {
    let scale = (width as f64 / f64::from(WIDTH)).min(height as f64 / f64::from(FRAME_HEIGHT));
    let drawn_width = (f64::from(WIDTH) * scale).round();
    let drawn_height = (f64::from(FRAME_HEIGHT) * scale).round();
    let left = ((width as f64 - drawn_width) / 2.0).floor();
    let top = ((height as f64 - drawn_height) / 2.0).floor();
    let x = f64::from(x) - left;
    let y = f64::from(y) - top;
    if !(0.0..drawn_width).contains(&x) || !(0.0..drawn_height).contains(&y) {
        return None;
    }
    Some((
        (x * f64::from(WIDTH) / drawn_width) as f32,
        (y * f64::from(FRAME_HEIGHT) / drawn_height) as f32,
    ))
}

pub fn touch_x_at(point: (f32, f32), size: (usize, usize)) -> Option<u32> {
    position_at(point, size).and_then(|(x, y)| (y >= HEIGHT as f32).then_some(x as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn touch_at(point: (f32, f32), size: (usize, usize)) -> Option<Zone> {
        touch_x_at(point, size).and_then(|x| Zone::at(x, WIDTH))
    }

    #[test]
    fn preview_taps_are_limited_to_the_three_touchbar_zones() {
        let size = (936, 750);
        for (x, y, expected) in [
            (0., 701., None),
            (0., 702., Some(Zone::Left)),
            (311., 749., Some(Zone::Left)),
            (312., 702., Some(Zone::Center)),
            (624., 702., Some(Zone::Right)),
            (935., 749., Some(Zone::Right)),
            (936., 749., None),
            (935., 750., None),
            (-1., 710., None),
        ] {
            assert_eq!(touch_at((x, y), size), expected);
        }
    }

    #[test]
    fn resized_preview_ignores_letterbox_margins() {
        assert_eq!(touch_at((0., 725.), (1136, 750)), None);
        assert_eq!(touch_at((256., 725.), (1136, 750)), Some(Zone::Left));
        assert_eq!(touch_at((880., 825.), (936, 950)), Some(Zone::Right));
        assert_eq!(touch_at((880., 850.), (936, 950)), None);
        assert_eq!(touch_at((0., 0.), (0, 0)), None);
    }
}
