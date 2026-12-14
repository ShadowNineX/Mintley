//! TRMNL X source-driver data. The gate driver advances every row even
//! during a local update. Neutral pairs leave the other pixels undriven.
use super::{GRAY_PASSES, HEIGHT, Refresh, WIDTH, gray4};

pub const ROW_BYTES: usize = WIDTH as usize / 4;
pub const FRAME_BYTES: usize = ROW_BYTES * HEIGHT as usize;

/// Mask off the 01 (black) lanes once the new arrow has its three passes.
/// The remaining 10 lanes whiten only pixels vacated by the old arrow.
#[inline]
pub fn partial_row(mode: Refresh, pass: u8, row: &[u8; ROW_BYTES], out: &mut [u8; ROW_BYTES]) {
    if matches!(mode, Refresh::Marker(_)) && pass >= super::PARTIAL_PASSES {
        for (byte, drive) in out.iter_mut().zip(row) {
            *byte = drive & 0xaa;
        }
    } else {
        out.copy_from_slice(row);
    }
}

// Expand a left-to-right, MSB-first mask to the X's mirrored 2-bit lanes.
// 00 is neutral, 01 darkens, 10 lightens. Never emit 11.
const fn lanes(bits: u8) -> u16 {
    let mut value = 0;
    let mut x = 0;
    while x < 8 {
        if bits & (0x80 >> x) != 0 {
            value |= 1 << (x * 2);
        }
        x += 1;
    }
    value
}

const DARK: [u16; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = lanes(i as u8);
        i += 1;
    }
    table
};

#[inline]
fn address(group: usize) -> usize {
    let groups = ROW_BYTES / 2;
    let row_end = (group / groups + 1) * ROW_BYTES;
    row_end - 2 * (1 + group % groups)
}

#[inline]
fn drive(before: u8, after: u8) -> [u8; 2] {
    let dark = DARK[(before & !after) as usize];
    let light = DARK[(!before & after) as usize] << 1;
    (dark | light).to_be_bytes()
}

/// Encode the final bus bytes directly in the panel's existing PSRAM scratch.
/// The reference and draw frame remain valid until scanout succeeds.
pub fn encode(last: &[u8], next: &[u8], mode: Refresh, out: &mut [u8]) -> bool {
    assert_eq!(last.len(), gray4::FRAME_BYTES);
    assert_eq!(out.len(), FRAME_BYTES);
    out.fill(0);
    gray4::transitions(last, next, mode, |group, before, after| {
        let start = address(group);
        out[start..start + 2].copy_from_slice(&drive(before, after));
    })
}

/// Build one mirrored enable map in existing panel scratch. The same bytes
/// gate every black, white and grayscale pass. No changes to the waveform.
pub fn region_mask(regions: &super::Regions, out: &mut [u8]) {
    assert_eq!(out.len(), FRAME_BYTES);
    out.fill(0);
    for (y, row) in out.as_chunks_mut::<ROW_BYTES>().0.iter_mut().enumerate() {
        for span in regions.spans(y) {
            row[ROW_BYTES - span.end / 4..ROW_BYTES - span.start / 4].fill(0xff);
        }
    }
}

#[inline]
pub fn gate(row: &mut [u8; ROW_BYTES], mask: &[u8; ROW_BYTES]) {
    for (drive, &enabled) in row.iter_mut().zip(mask) {
        *drive &= enabled;
    }
}

/// The stock X clear alternates eight black and eight white passes. The
/// calibrated gray waveform always starts and ends with a neutral scan.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FullPass {
    Solid(u8),
    Gray(usize),
}

pub fn full_passes(slow: bool) -> impl Iterator<Item = FullPass> {
    use FullPass::{Gray, Solid};
    let cycles = if slow { 2 } else { 1 };
    (0..cycles)
        .flat_map(|_| {
            std::iter::repeat_n(Solid(0x55), 8).chain(std::iter::repeat_n(Solid(0xaa), 8))
        })
        .chain([Solid(0)])
        .chain((0..GRAY_PASSES as usize).map(Gray))
        .chain([Solid(0)])
}

/// Two mirrored 2-bit drive codes per packed Gray4 byte for one pass.
/// The waveform is extracted from the pinned X calibration at build time.
pub fn gray_lut(waveform: &[u8; 16 * GRAY_PASSES as usize], pass: usize) -> [u8; 256] {
    assert!(pass < GRAY_PASSES as usize);
    let code = |shade: usize| waveform[shade * GRAY_PASSES as usize + pass];
    std::array::from_fn(|pair| code(pair >> 4) | (code(pair & 15) << 2))
}

#[inline]
pub fn gray_row(lut: &[u8; 256], pixels: &[u8; gray4::ROW_BYTES], out: &mut [u8; ROW_BYTES]) {
    for (&[a, b], byte) in pixels.as_chunks::<2>().0.iter().zip(out.iter_mut().rev()) {
        *byte = lut[a as usize] | (lut[b as usize] << 4);
    }
}

#[cfg(test)]
#[path = "../../../tests/drivers/display/scan.rs"]
mod tests;
