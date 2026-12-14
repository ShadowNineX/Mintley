//! FastEPD's native 4-bit pixel order and per-pixel refresh masks.
use super::{HEIGHT, WIDTH};

pub const ROW_BYTES: usize = WIDTH as usize / 2;
pub const FRAME_BYTES: usize = ROW_BYTES * HEIGHT as usize;

/// Black is 0, white is 15. The X is mirrored horizontally at scanout.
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

/// A minute tick can erase old digits and draw new ones in the same byte.
/// Check each nibble so a darker neighbor cannot hide a pale edge.
pub(super) fn lightens_status(last: &[u8], next: &[u8]) -> bool {
    let end = super::STATUS_HEIGHT as usize * ROW_BYTES;
    last[..end]
        .iter()
        .zip(&next[..end])
        .any(|(&old, &new)| old >> 4 < new >> 4 || old & 15 < new & 15)
}

/// A black/white transition is exact in FastEPD's one-bit mask. Unchanged
/// pixels may be any shade, including the other nibble of a changed byte.
/// Bound the work to small edits. Larger changes need a quality pass.
pub fn small_ink_change(last: &[u8], next: &[u8]) -> bool {
    small_change(last, next, true, FRAME_BYTES * 2 / 24)
}

/// Two 20 × 40 triangular markers fit within 1K pixels. Keep larger edits on the
/// normal quality budget even when they coincide with a focus move.
pub(super) fn marker_change(last: &[u8], next: &[u8]) -> bool {
    small_change(last, next, true, 1024)
}

/// Within one layout, text edits and live digits may have antialiased
/// edges. Keep the same area limit as a binary focus outline.
pub(super) fn small_edit(last: &[u8], next: &[u8]) -> bool {
    small_change(last, next, false, FRAME_BYTES * 2 / 24)
}

fn small_change(last: &[u8], next: &[u8], binary: bool, mut budget: usize) -> bool {
    if last.len() != FRAME_BYTES || next.len() != FRAME_BYTES {
        return false;
    }
    for (old, new) in last
        .as_chunks::<ROW_BYTES>()
        .0
        .iter()
        .zip(next.as_chunks::<ROW_BYTES>().0)
    {
        if old == new {
            continue;
        }
        for (&a, &b) in old.iter().zip(new) {
            if a == b {
                continue;
            }
            for (from, to) in [(a >> 4, b >> 4), (a & 15, b & 15)] {
                if from != to {
                    if budget == 0 || (binary && !matches!((from, to), (0, 15) | (15, 0))) {
                        return false;
                    }
                    budget -= 1;
                }
            }
        }
    }
    true
}

/// Two full-width 1-bit planes for the native FastEPD menu update. A small
/// screen-anchored threshold pattern keeps light focus fills visible. Equal
/// groups can stay zero in both planes, even over a grayscale photograph.
pub fn preview(last: &[u8], next: &[u8], scratch: &mut [u8]) -> bool {
    transition(last, next, scratch, super::Refresh::Partial)
}

pub fn transition(last: &[u8], next: &[u8], scratch: &mut [u8], mode: super::Refresh) -> bool {
    assert_eq!(last.len(), scratch.len() * 2);
    scratch.fill(0);
    let (before, after) = scratch.split_at_mut(scratch.len() / 2);
    transitions(last, next, mode, |i, a, b| {
        before[i] = a;
        after[i] = b;
    })
}

/// Emit only groups with at least one transition. Both the virtual panel
/// and native scan encoder start from neutral so identical rows cost no work.
pub(super) fn transitions(
    last: &[u8],
    next: &[u8],
    mode: super::Refresh,
    mut emit: impl FnMut(usize, u8, u8),
) -> bool {
    assert_eq!(last.len(), next.len());
    assert!(last.len().is_multiple_of(4));
    let mut changed = false;
    for (row, (old, new)) in last
        .chunks(ROW_BYTES)
        .zip(next.chunks(ROW_BYTES))
        .enumerate()
    {
        let start = row * (ROW_BYTES / 4);
        if old == new {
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
            let (a, b) = if a == b {
                (0, 0)
            } else if mode == super::Refresh::StrongPartial {
                text_transition(a, b, [7; 2])
            } else if mode == super::Refresh::TextPartial {
                text_transition(a, b, thresholds)
            } else {
                (pack(a), pack(b))
            };
            if a != b {
                emit(start + i, a, b);
                changed = true;
            }
        }
    }
    changed
}

// On a solid white background, remove even the pale edge pixels that a
// previous grayscale repaint may have left behind. A shared mid-tone cutoff
// keeps live digits sharp. Menu text uses the same spatial thresholds as
// previews so gray dividers remain visible. Equal pixels stay neutral.
fn text_transition(old: &[u8; 4], new: &[u8; 4], cutoffs: [u8; 2]) -> (u8, u8) {
    let (mut before, mut after) = (0, 0);
    for (&a, &b) in old.iter().zip(new) {
        for ((from, to), cutoff) in [(a >> 4, b >> 4), (a & 15, b & 15)]
            .into_iter()
            .zip(cutoffs)
        {
            before <<= 1;
            after <<= 1;
            if from != to {
                // The old framebuffer records intended grays, not the
                // pigment left by a previous grayscale or partial pass.
                // Drive the target even when both grays share a cutoff.
                if to > cutoff {
                    after |= 1;
                } else {
                    before |= 1;
                }
            }
        }
    }
    (before, after)
}

#[cfg(test)]
#[path = "../../../tests/drivers/display/gray4.rs"]
mod tests;
