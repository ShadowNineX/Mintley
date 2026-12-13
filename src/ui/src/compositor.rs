use embedded_graphics::{pixelcolor::Gray4, prelude::*, primitives::Rectangle};
use mintley_core::display::Bitmap;
use mintley_drivers::display::{HEIGHT, WIDTH};

const STATUS_HEIGHT: u32 = 68;
const FOOTER_HEIGHT: u32 = 116;
pub(super) const TOAST_WIDTH: u32 = 1140;
pub(super) const TOAST_HEIGHT: u32 = 85;

pub(super) fn toast_top(fullscreen: bool) -> u32 {
    let footer = if fullscreen { 0 } else { FOOTER_HEIGHT };
    HEIGHT - footer - 18 - TOAST_HEIGHT
}

pub(super) fn compose<T: DrawTarget<Color = Gray4>>(
    target: &mut T,
    image: Bitmap<'_>,
    fullscreen: bool,
    toast_visible: bool,
) -> Result<(), T::Error> {
    let top = if fullscreen { 0 } else { STATUS_HEIGHT };
    let bottom = if fullscreen { 0 } else { FOOTER_HEIGHT };
    let area = Rectangle::new(
        Point::new(0, top as i32),
        Size::new(WIDTH, HEIGHT - top - bottom),
    );
    let (source_width, source_height) = image.size();
    let panel_proportions =
        u64::from(source_width) * u64::from(HEIGHT) == u64::from(source_height) * u64::from(WIDTH);
    let fitted = if panel_proportions {
        // Map panel-ready slides into the viewport reserved for app content.
        area
    } else {
        let scale = |extent, numerator, denominator, max| {
            (u64::from(extent) * u64::from(numerator) / u64::from(denominator))
                .clamp(1, u64::from(max)) as u32
        };
        let height = scale(
            area.size.width,
            source_height,
            source_width,
            area.size.height,
        );
        let width = scale(height, source_width, source_height, area.size.width);
        let offset = Point::new(
            ((area.size.width - width) / 2) as i32,
            ((area.size.height - height) / 2) as i32,
        );
        Rectangle::new(area.top_left + offset, Size::new(width, height))
    };
    if !toast_visible {
        return paint(target, area, fitted, image);
    }

    let top = toast_top(fullscreen);
    let bottom = top + TOAST_HEIGHT;
    let left = (WIDTH - TOAST_WIDTH) / 2;
    let right = left + TOAST_WIDTH;
    for (x, y, width, height) in [
        (0, 0, WIDTH, top),
        (0, bottom, WIDTH, HEIGHT - bottom),
        (0, top, left, TOAST_HEIGHT),
        (right, top, WIDTH - right, TOAST_HEIGHT),
    ] {
        let region = Rectangle::new(Point::new(x as i32, y as i32), Size::new(width, height));
        paint(target, area.intersection(&region), fitted, image)?;
    }
    Ok(())
}

fn paint<T: DrawTarget<Color = Gray4>>(
    target: &mut T,
    region: Rectangle,
    fitted: Rectangle,
    image: Bitmap<'_>,
) -> Result<(), T::Error> {
    target.fill_solid(&region, Gray4::WHITE)?;
    let visible = fitted.intersection(&region);
    let (source_width, source_height) = image.size();
    let offset = visible.top_left - fitted.top_left;
    let grays = (0..visible.size.height).flat_map(|y| {
        let sy = (u64::from(offset.y as u32 + y) * u64::from(source_height)
            / u64::from(fitted.size.height)) as u32;
        (0..visible.size.width).map(move |x| {
            let sx = (u64::from(offset.x as u32 + x) * u64::from(source_width)
                / u64::from(fitted.size.width)) as u32;
            Gray4::new(image.gray(sx, sy))
        })
    });
    target.fill_contiguous(&visible, grays)
}
