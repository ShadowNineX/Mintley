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
mod tests {
    use super::*;

    #[test]
    fn packed_pixels_preserve_the_other_nibble_and_clip_to_the_panel() {
        let mut bytes = [0xff; ROW_BYTES * 2];
        put(&mut bytes, 0, 0, 0);
        assert_eq!(bytes[0], 0x0f);
        put(&mut bytes, 1, 0, 7);
        put(&mut bytes, WIDTH as i32 - 1, 0, 8);
        put(&mut bytes, 0, 1, 12);
        put(&mut bytes, WIDTH as i32, 0, 0);
        put(&mut bytes, -1, 1, 0);
        put(&mut bytes, 0, -1, 0);
        put(&mut bytes, 0, HEIGHT as i32, 0);
        assert_eq!(bytes[0], 0x07);
        assert_eq!(bytes[ROW_BYTES - 1], 0xf8);
        assert_eq!(bytes[ROW_BYTES], 0xcf);
        assert_eq!(FRAME_BYTES, 1_314_144);
    }

    #[test]
    fn ignores_repaints_and_periodically_cleans_the_panel() {
        let last = [1, 1, 1, 1, 1];
        let next = [1, 2, 1, 2, 1];
        assert_eq!(plan(&[], &last, 0, false), Some(Waveform::Slow));
        assert_eq!(plan(&last, &last, 8, true), None);
        assert_eq!(plan(&last, &next, 7, false), Some(Waveform::Fast(1..4)));
        assert_eq!(plan(&last, &next, 7, true), Some(Waveform::Fast(0..5)));
        assert_eq!(plan(&last, &next, 8, false), Some(Waveform::Slow));
    }

    #[test]
    fn single_row_dirt_at_either_edge_has_a_valid_clip() {
        let last = [0; 4];
        assert_eq!(
            plan(&last, &[1, 0, 0, 0], 1, false),
            Some(Waveform::Fast(0..2))
        );
        assert_eq!(
            plan(&last, &[0, 0, 0, 1], 1, false),
            Some(Waveform::Fast(2..4))
        );
    }
}
