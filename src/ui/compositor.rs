use crate::drivers::display::{HEIGHT, STATUS_HEIGHT, WIDTH};
use crate::os::display::Bitmap;
use embedded_graphics::{pixelcolor::Gray4, prelude::*, primitives::Rectangle};

pub(super) const FOOTER_HEIGHT: u32 = 96;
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
    navigation_hidden: bool,
    toast_visible: bool,
) -> Result<(), T::Error> {
    let top = if fullscreen { 0 } else { STATUS_HEIGHT };
    let bottom = if fullscreen || navigation_hidden {
        0
    } else {
        FOOTER_HEIGHT
    };
    let area = Rectangle::new(
        Point::new(0, top as i32),
        Size::new(WIDTH, HEIGHT - top - bottom),
    );
    let fitted = contain(area, image.size());
    if !toast_visible {
        return paint(target, area, fitted, image);
    }

    let top = toast_top(fullscreen || navigation_hidden);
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

/// Use the limiting axis of the actual app viewport, rounding only once.
fn contain(area: Rectangle, (width, height): (u32, u32)) -> Rectangle {
    let (w, h) = (u64::from(width), u64::from(height));
    let (aw, ah) = (u64::from(area.size.width), u64::from(area.size.height));
    let size = if w * ah >= h * aw {
        Size::new(area.size.width, ((aw * h + w / 2) / w).max(1) as u32)
    } else {
        Size::new(((ah * w + h / 2) / h).max(1) as u32, area.size.height)
    };
    let padding = area.size - size;
    Rectangle::new(
        area.top_left + Point::new((padding.width / 2) as i32, (padding.height / 2) as i32),
        size,
    )
}

/// Nearest source pixels including both edges. Carry the fractional step
/// across each span so the S3 never performs a 64-bit divide per pixel.
fn samples(source: u32, fitted: u32, start: u32, count: u32) -> impl Iterator<Item = u32> + Clone {
    let last = source - 1;
    let span = (fitted - 1).max(1);
    let initial = u64::from(start) * u64::from(last) + u64::from(span / 2);
    let mut pixel = (initial / u64::from(span)) as u32;
    let mut fraction = (initial % u64::from(span)) as u32;
    let step = last / span;
    let remainder = last % span;
    (0..count).map(move |_| {
        let sample = pixel;
        fraction += remainder;
        pixel = pixel.saturating_add(step);
        if fraction >= span {
            fraction -= span;
            pixel = pixel.saturating_add(1);
        }
        sample
    })
}

fn paint<T: DrawTarget<Color = Gray4>>(
    target: &mut T,
    region: Rectangle,
    fitted: Rectangle,
    image: Bitmap<'_>,
) -> Result<(), T::Error> {
    let visible = fitted.intersection(&region);
    if visible.size.width == 0 || visible.size.height == 0 {
        return target.fill_solid(&region, Gray4::WHITE);
    }

    let offset = visible.top_left - fitted.top_left;
    let (w, h) = image.size();
    let columns = samples(w, fitted.size.width, offset.x as u32, visible.size.width);
    let mut rows = samples(h, fitted.size.height, offset.y as u32, visible.size.height);
    let left = (visible.top_left.x - region.top_left.x) as usize;
    let right = (region.size.width - visible.size.width) as usize - left;
    let white = |count| core::iter::repeat_n(Gray4::WHITE, count);

    // One write per pixel, including the margins. Single rows use the
    // panel driver's packed four-bit path and need no scaled frame buffer.
    for y in region.rows() {
        let line = Rectangle::new(
            Point::new(region.top_left.x, y),
            Size::new(region.size.width, 1),
        );
        if y >= visible.top_left.y
            && let Some(sy) = rows.next()
        {
            let pixels = columns.clone().map(|sx| Gray4::new(image.gray(sx, sy)));
            target.fill_contiguous(&line, white(left).chain(pixels).chain(white(right)))?;
        } else {
            target.fill_contiguous(&line, white(region.size.width as usize))?;
        }
    }
    Ok(())
}
