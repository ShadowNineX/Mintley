//! FastEPD's native 4-bit pixel order and per-pixel refresh masks.
use super::{HEIGHT, WIDTH};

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

pub const MASK_BYTES: usize = FRAME_BYTES / 4;

#[inline]
pub fn thresholds(y: usize) -> [u8; 2] {
    if y.is_multiple_of(2) {
        [14, 8]
    } else {
        [10, 12]
    }
}

pub fn status_only(last: &[u8], next: &[u8]) -> bool {
    let start = super::STATUS_HEIGHT as usize * ROW_BYTES;
    last.len() == FRAME_BYTES && next.len() == FRAME_BYTES && last[start..] == next[start..]
}

/// Two full-width 1-bit planes for the native FastEPD menu update. A small
/// screen-anchored threshold pattern keeps light focus fills visible. Equal
/// groups can stay zero in both planes, even over a grayscale photograph.
pub fn preview(last: &[u8], next: &[u8], scratch: &mut [u8]) -> bool {
    assert_eq!(last.len(), next.len());
    assert_eq!(last.len(), scratch.len() * 2);
    let (before, after) = scratch.split_at_mut(scratch.len() / 2);
    let mut changed = false;
    for (row, (old, new)) in last
        .chunks(ROW_BYTES)
        .zip(next.chunks(ROW_BYTES))
        .enumerate()
    {
        let start = row * (ROW_BYTES / 4);
        let end = start + old.len() / 4;
        if old == new {
            before[start..end].fill(0);
            after[start..end].fill(0);
            continue;
        }
        let thresholds = thresholds(row);
        let pack = |group: &[u8; 4]| {
            let mut value = 0u8;
            for byte in group {
                value = (value << 2)
                    | (u8::from(byte >> 4 > thresholds[0]) << 1)
                    | u8::from(byte & 15 > thresholds[1]);
            }
            value
        };
        for (i, (a, b)) in old
            .as_chunks::<4>()
            .0
            .iter()
            .zip(new.as_chunks::<4>().0)
            .enumerate()
        {
            let (a, b) = if a == b { (0, 0) } else { (pack(a), pack(b)) };
            before[start + i] = a;
            after[start + i] = b;
            changed |= a != b;
        }
    }
    changed
}

#[cfg(test)]
#[path = "../../../tests/drivers/display/gray4.rs"]
mod tests;
