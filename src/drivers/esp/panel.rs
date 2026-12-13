//! TRMNL X panel and the I/O expander shared with its ESP32-C5.

mod power;

use embedded_graphics::{
    pixelcolor::{Gray4, GrayColor},
    prelude::*,
};
use esp_idf_sys::{self as sys, EspError, fastepd as epd};
use mintley::drivers::display::{
    DisplayDriver, FrameUpdate, HEIGHT, WIDTH,
    gray4::{self, FRAME_BYTES, ROW_BYTES, Waveform},
};
use std::{ptr, slice, sync::Mutex};

const IO_ERROR: EspError = EspError::from_infallible::<{ sys::ESP_FAIL }>();
const INVALID_STATE: EspError =
    EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>();
const NO_MEMORY: EspError = EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM as i32 }>();
static GRAY_TABLE: &[u8; 16 * 9] = include_bytes!(concat!(env!("OUT_DIR"), "/graytable.bin"));

// FastEPD owns process-global LCD, lookup table and I2C handles. Take it once
// per boot. Serialize modem access with every panel operation using the bus.
#[derive(PartialEq)]
enum Lifecycle {
    New,
    Ready,
    Stopped,
}
static BOARD: Mutex<Lifecycle> = Mutex::new(Lifecycle::New);

fn ready() -> Result<std::sync::MutexGuard<'static, Lifecycle>, EspError> {
    let guard = BOARD.lock().map_err(|_| INVALID_STATE)?;
    if *guard != Lifecycle::Ready {
        return Err(INVALID_STATE);
    }
    Ok(guard)
}

pub fn modem_reset() -> Result<(), EspError> {
    let _guard = ready()?;
    power::reset_modem()
}

pub fn modem_off() -> Result<(), EspError> {
    let _guard = ready()?;
    power::modem_enabled(false)
}

pub struct Panel {
    state: epd::FASTEPDSTATE,
    rows: Vec<u32>,
    pending: Vec<u32>,
    cycle: u8,
}

impl Panel {
    /// Open after I2C0 is configured on the X's shared GPIO39/40 bus.
    pub fn open() -> Result<Self, EspError> {
        let mut board = BOARD.lock().map_err(|_| INVALID_STATE)?;
        if *board != Lifecycle::New {
            return Err(INVALID_STATE);
        }
        power::prepare()?;
        *board = Lifecycle::Stopped;
        // SAFETY: FastEPD initializes its POD state from zero. The X init
        // allocates pCurrent, pTemp and dma_buf and keeps no pointer to state.
        let mut state: epd::FASTEPDSTATE = unsafe { std::mem::zeroed() };
        let rc = unsafe { epd::bbepInitPanel(&mut state, epd::BB_PANEL_TRMNL_X as i32, 0) };
        // Drop must be able to acquire the bus even if configuration fails.
        drop(board);
        let mut panel = Self {
            state,
            rows: Vec::new(),
            pending: Vec::new(),
            cycle: 0,
        };
        check(rc)?;
        let state = &mut panel.state;
        if state.pCurrent.is_null() || state.pTemp.is_null() || state.dma_buf.is_null() {
            return Err(NO_MEMORY);
        }
        if (state.native_width, state.native_height) != (WIDTH as i32, HEIGHT as i32)
            || state.iVCOM != -1100
            || state.panelDef.bus_width != 16
            || state.panelDef.ioPWR_Good != 14
        {
            return Err(INVALID_STATE);
        }
        state.iPartialPasses = 3;
        state.iFullPasses = 3;
        check(unsafe { epd::bbepSetMode(state, epd::BB_MODE_4BPP as i32) })?;
        // FastEPD retains the pointer. The stock X table lives for all of boot.
        check(unsafe { epd::bbepSetCustomMatrix(state, GRAY_TABLE.as_ptr(), GRAY_TABLE.len()) })?;
        // Initialize both nibbles before any single-pixel writes can read them.
        unsafe { state.pCurrent.write_bytes(0xff, FRAME_BYTES) };
        power::configure()?;
        // Avoid allocating or fragmenting the heap on every repaint.
        for rows in [&mut panel.rows, &mut panel.pending] {
            rows.try_reserve_exact(HEIGHT as usize)
                .map_err(|_| NO_MEMORY)?;
        }
        *BOARD.lock().map_err(|_| INVALID_STATE)? = Lifecycle::Ready;
        Ok(panel)
    }

    /// Leave the frame and LCD peripheral intact across light sleep.
    pub fn power_down(&mut self) -> Result<(), EspError> {
        let _guard = ready()?;
        power::off(&mut self.state)
    }

    fn update(&mut self, waveform: Waveform) -> Result<(), EspError> {
        let _guard = ready()?;
        let mut rect;
        let (clear, clip) = match waveform {
            Waveform::Slow => (epd::CLEAR_SLOW, ptr::null_mut()),
            Waveform::Fast(rows) => {
                rect = epd::BB_RECT {
                    x: 0,
                    y: rows.start as i32,
                    w: WIDTH as i32,
                    h: rows.len() as i32,
                };
                (epd::CLEAR_FAST, &mut rect as *mut _)
            }
        };
        let state = &mut self.state;
        let refresh = power::on(state).and_then(|()| {
            // SAFETY: The powered, initialized state and clip live for this
            // synchronous update. FastEPD drives its own mirrored DMA scanout.
            check(unsafe { epd::bbepFullUpdate(state, clear as i32, false, clip) })
        });
        // Also shut down when power-good or the transfer failed.
        let shutdown = power::off(state);
        refresh.and(shutdown)
    }
}

fn check(status: i32) -> Result<(), EspError> {
    match status as u32 {
        epd::BBEP_SUCCESS => Ok(()),
        epd::BBEP_ERROR_NO_MEMORY => Err(NO_MEMORY),
        _ => Err(IO_ERROR),
    }
}

impl OriginDimensions for Panel {
    fn size(&self) -> Size {
        Size::new(WIDTH, HEIGHT)
    }
}

impl DrawTarget for Panel {
    type Color = Gray4;
    type Error = EspError;

    fn draw_iter<I: IntoIterator<Item = Pixel<Gray4>>>(
        &mut self,
        pixels: I,
    ) -> Result<(), EspError> {
        // SAFETY: bbepSetPanelSize allocated width * height / 2 writable
        // bytes. No FastEPD transfer can run during this exclusive borrow.
        let frame = unsafe { slice::from_raw_parts_mut(self.state.pCurrent, FRAME_BYTES) };
        for Pixel(p, color) in pixels {
            gray4::put(frame, p.x, p.y, color.luma());
        }
        Ok(())
    }
}

impl DisplayDriver for Panel {
    type Target = Self;
    type Error = EspError;

    fn target(&mut self) -> &mut Self {
        self
    }

    fn present(&mut self, update: FrameUpdate) -> Result<bool, EspError> {
        if matches!(update, FrameUpdate::Unchanged) && !self.rows.is_empty() {
            return Ok(false);
        }
        // Compare finished rows, not intermediate draws. A second full frame
        // would cost another 1.25 MiB, and FastEPD's pPrevious aliases pCurrent.
        let frame = unsafe { slice::from_raw_parts(self.state.pCurrent, FRAME_BYTES) };
        self.pending.clear();
        self.pending.extend(
            frame
                .chunks_exact(ROW_BYTES)
                .map(|row| unsafe { sys::esp_rom_crc32_le(0, row.as_ptr(), ROW_BYTES as u32) }),
        );
        let scene = matches!(update, FrameUpdate::Scene);
        let Some(waveform) = gray4::plan(&self.rows, &self.pending, self.cycle, scene) else {
            return Ok(false);
        };
        if let Err(error) = self.update(waveform) {
            self.rows.clear();
            return Err(error);
        }
        std::mem::swap(&mut self.rows, &mut self.pending);
        self.cycle = self.cycle.wrapping_add(1);
        Ok(true)
    }
}

impl Drop for Panel {
    fn drop(&mut self) {
        let mut guard = BOARD.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Lifecycle::Stopped;
        let state = &mut self.state;
        let _ = power::off(state);
        // SAFETY: Follow FASTEPD::deInit before freeing the three independent
        // allocations. On failed pTemp allocation FastEPD freed pCurrent
        // itself. pPrevious must never be freed separately.
        unsafe {
            if let Some(deinit) = state.pfnIODeInit {
                deinit(ptr::from_mut(state).cast());
            }
            epd::bbepIODeInit();
            if !state.pTemp.is_null() {
                sys::heap_caps_free(state.pTemp.cast());
                sys::heap_caps_free(state.pCurrent.cast());
            }
            sys::heap_caps_free(state.dma_buf.cast());
        }
    }
}
