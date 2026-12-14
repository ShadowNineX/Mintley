//! Serialized X scanout. Only the LCD transport, DMA callback and gate
//! strobes live in the IDF binding. Compute the next row while DMA is busy.
use super::{DMA_STRIDE, FRAME_BYTES, GRAY_TABLE, HEIGHT, power, scan};
use esp_idf_sys::{self as sys, EspError, fastepd as epd};
use mintley::drivers::display::{Refresh, Regions, gray4};
use std::slice;

type State = epd::FASTEPDSTATE;
type Row = [u8; scan::ROW_BYTES];

fn powered(
    state: &mut State,
    draw: impl FnOnce(&mut State) -> Result<(), EspError>,
) -> Result<(), EspError> {
    // A previous timeout can leave a row in flight. Never start the gates
    // or reuse either DMA buffer until the completion callback has run.
    // SAFETY: Panel holds the board lock and the LCD is initialized.
    EspError::convert(unsafe { epd::mintleyXWait() })?;
    let result = power::on(state).and_then(|()| draw(state));
    result.and(power::off(state))
}

pub(super) fn partial(state: &mut State, data: &[u8], mode: Refresh) -> Result<(), EspError> {
    let passes = mode.partial_passes().ok_or(super::INVALID_STATE)?;
    let rows = data.as_chunks::<{ scan::ROW_BYTES }>().0;
    powered(state, |state| {
        for index in 0..passes {
            pass(state, |y, out| {
                scan::partial_row(mode, index, &rows[y], out)
            })?;
        }
        solid(state, 0)
    })
}

pub(super) fn calibrated(
    state: &mut State,
    slow: bool,
    regions: Option<&Regions>,
) -> Result<(), EspError> {
    let mask = regions.map(|regions| {
        // SAFETY: pTemp is independent of pCurrent and the DMA buffers.
        // Panel::open validated native geometry. Prepare before power-up.
        let scratch = unsafe { slice::from_raw_parts_mut(state.pTemp, scan::FRAME_BYTES) };
        scan::region_mask(regions, scratch);
        scratch.as_chunks::<{ scan::ROW_BYTES }>().0
    });
    // SAFETY: Panel::open validated the X's separate PSRAM frame. The
    // transport only writes the DMA rows, never the source image.
    let frame = unsafe { slice::from_raw_parts(state.pCurrent, FRAME_BYTES) };
    let rows = frame.as_chunks::<{ gray4::ROW_BYTES }>().0;
    powered(state, |state| {
        for step in scan::full_passes(slow) {
            match step {
                scan::FullPass::Solid(ink) => pass(state, |y, out| {
                    out.fill(ink);
                    if let Some(enabled) = mask {
                        scan::gate(out, &enabled[y]);
                    }
                })?,
                scan::FullPass::Gray(index) => {
                    let lut = scan::gray_lut(GRAY_TABLE, index);
                    pass(state, |y, out| {
                        scan::gray_row(&lut, &rows[y], out);
                        if let Some(enabled) = mask {
                            scan::gate(out, &enabled[y]);
                        }
                    })?;
                }
            }
            unsafe { sys::esp_rom_delay_us(230) };
        }
        Ok(())
    })
}

fn solid(state: &mut State, ink: u8) -> Result<(), EspError> {
    pass(state, |_, out| out.fill(ink))?;
    unsafe { sys::esp_rom_delay_us(230) };
    Ok(())
}

fn pass(state: &mut State, mut fill: impl FnMut(usize, &mut Row)) -> Result<(), EspError> {
    // SAFETY: Panel owns the locked bus. Each of the two independent DMA
    // rows has its own neutral padding. mintleyXRow waits for the preceding
    // submission before starting this one. Wait for the final row here too
    // so the next gate start or power-down cannot race the LCD peripheral.
    unsafe {
        epd::mintleyXStart(state);
        for y in 0..HEIGHT as usize {
            let dma = state.dma_buf.add((y % 2) * DMA_STRIDE);
            fill(y, &mut *dma.cast::<Row>());
            EspError::convert(epd::mintleyXRow(state, dma, DMA_STRIDE, y != 0))?;
        }
        EspError::convert(epd::mintleyXWait())
    }
}
