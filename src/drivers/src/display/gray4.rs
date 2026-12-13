//! FastEPD's native 4-bit pixel order and grayscale refresh windows.
use super::{HEIGHT, WIDTH};
use core::ops::Range;

pub const ROW_BYTES: usize = WIDTH as usize / 2;
pub const FRAME_BYTES: usize = ROW_BYTES * HEIGHT as usize;

/// Black is 0, white is 15. FastEPD mirrors the bus transfer internally.
#[inline]
pub fn put(frame: &mut [u8], x: i32, y: i32, luma: u8) {
    if x as u32 >= WIDTH || y as u32 >= HEIGHT {
        return;
    }
    let byte = &mut frame[y as usize * ROW_BYTES + x as usize / 2];
    let shift = if x & 1 == 0 { 4 } else { 0 };
    *byte = (*byte & !(0xf << shift)) | ((luma & 0xf) << shift);
}

/// Grayscale uses a full waveform even when clipped. FastEPD's differential
/// update requires a previous plane that aliases live pixels in 4-bit mode.
#[derive(Debug, PartialEq, Eq)]
pub enum Waveform {
    Slow,
    Fast(Range<usize>),
}

/// Compare one checksum per row. Only advance the counter after a successful
/// transfer. The stock X uses a longer cleaning cycle every eighth refresh.
pub fn plan(last: &[u32], next: &[u32], cycle: u8, scene_changed: bool) -> Option<Waveform> {
    if last.len() != next.len() {
        return Some(Waveform::Slow);
    }
    let mut rows = last.iter().zip(next);
    let start = rows.position(|(a, b)| a != b)?;
    if cycle.is_multiple_of(8) {
        return Some(Waveform::Slow);
    }
    let height = next.len();
    if scene_changed {
        return Some(Waveform::Fast(0..height));
    }
    // bbepFixRect rejects a single row. Expand it without going off-panel.
    let end = rows
        .rposition(|(a, b)| a != b)
        .map_or(start + 1, |i| start + i + 2);
    Some(Waveform::Fast(
        start.min(height.saturating_sub(2))..end.max(start + 2).min(height),
    ))
}

#[cfg(test)]
#[path = "../../../../tests/drivers/display/gray4.rs"]
mod tests;
