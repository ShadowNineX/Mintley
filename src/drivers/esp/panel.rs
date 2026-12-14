//! TRMNL X panel and the I/O expander shared with its ESP32-C5.

mod power;
mod scanout;

use embedded_graphics::{
    pixelcolor::{Gray4, GrayColor},
    prelude::*,
};
use esp_idf_sys::{self as sys, EspError, fastepd as epd};
use mintley::drivers::display::{
    DisplayDriver, FrameUpdate, GRAY_PASSES, HEIGHT, Refresh, RefreshPolicy, WIDTH,
    gray4::{self, FRAME_BYTES},
    scan,
};
use std::{ptr, slice, sync::Mutex};

const IO_ERROR: EspError = EspError::from_infallible::<{ sys::ESP_FAIL }>();
const INVALID_STATE: EspError =
    EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>();
const NO_MEMORY: EspError = EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM as i32 }>();
const GRAY_TABLE: &[u8; 16 * GRAY_PASSES as usize] =
    include_bytes!(concat!(env!("OUT_DIR"), "/graytable.bin"));
const LINE_PADDING: usize = 44;
const DMA_STRIDE: usize = scan::ROW_BYTES + LINE_PADDING;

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
    last: Vec<u8>,
    refresh: RefreshPolicy,
    interactive: bool,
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
            last: Vec::new(),
            refresh: RefreshPolicy::default(),
            interactive: false,
        };
        check(rc)?;
        let state = &mut panel.state;
        if state.pCurrent.is_null() || state.pTemp.is_null() || state.dma_buf.is_null() {
            return Err(NO_MEMORY);
        }
        if (state.native_width, state.native_height) != (WIDTH as i32, HEIGHT as i32)
            || state.iVCOM != -1100
            || state.iFlags != epd::BB_PANEL_FLAG_MIRROR_X as i32
            || state.panelDef.iLinePadding != LINE_PADDING as i32
            || state.panelDef.bus_speed != 26_666_666
            || state.panelDef.bus_width != 16
            || state.panelDef.ioPWR_Good != 14
        {
            return Err(INVALID_STATE);
        }
        // FastEPD allocates two rows but only one complete padding region.
        // Keep both aligned 512-byte submissions disjoint, including their
        // trailing clocks. No transfer has been started at this point.
        // SAFETY: dma_buf is an independent heap_caps allocation owned by
        // this state. Drop releases whichever allocation remains installed.
        unsafe {
            let rows = sys::heap_caps_aligned_alloc(16, 2 * DMA_STRIDE, sys::MALLOC_CAP_DMA);
            if rows.is_null() {
                return Err(NO_MEMORY);
            }
            sys::heap_caps_free(state.dma_buf.cast());
            state.dma_buf = rows.cast();
            state.dma_buf.write_bytes(0, 2 * DMA_STRIDE);
        }
        // Initialize both nibbles before any single-pixel writes can read them.
        unsafe { state.pCurrent.write_bytes(0xff, FRAME_BYTES) };
        power::configure()?;
        // FastEPD's pPrevious is inside pCurrent in 4-bit mode. Keep our
        // own reference frame for differential scanout.
        panel
            .last
            .try_reserve_exact(FRAME_BYTES)
            .map_err(|_| NO_MEMORY)?;
        *BOARD.lock().map_err(|_| INVALID_STATE)? = Lifecycle::Ready;
        Ok(panel)
    }

    /// Leave the frame and LCD peripheral intact across light sleep.
    pub fn power_down(&mut self) -> Result<(), EspError> {
        let _guard = ready()?;
        power::off(&mut self.state)
    }

    pub fn preview(&mut self, interactive: bool) {
        self.interactive = interactive;
    }

    pub fn set_marker_erase(&mut self, passes: u8) -> bool {
        let Some(erase) = mintley::drivers::display::MarkerErase::new(passes) else {
            return false;
        };
        self.refresh.set_marker_erase(erase);
        true
    }

    pub fn settle(&mut self) -> Result<(), EspError> {
        let Some(mode) = self.refresh.settle() else {
            return Ok(());
        };
        let _guard = ready()?;
        let result = if mode == Refresh::Regional {
            scanout::calibrated(&mut self.state, true, Some(self.refresh.regions()))
        } else {
            self.full(mode)
        };
        if result.is_err() {
            self.refresh.reset_history();
            self.last.clear();
        }
        result
    }

    fn fast(&mut self, mode: Refresh) -> Result<(), EspError> {
        let state = &mut self.state;
        // SAFETY: Panel::open verified the X geometry. These are independent
        // Gray4 and 2-bit buffers allocated by bbepSetPanelSize.
        let frame = unsafe { slice::from_raw_parts(state.pCurrent, FRAME_BYTES) };
        let drive = unsafe { slice::from_raw_parts_mut(state.pTemp, scan::FRAME_BYTES) };
        if !scan::encode(&self.last, frame, mode, drive) {
            return Ok(());
        }
        scanout::partial(state, drive, mode)
    }

    fn full(&mut self, mode: Refresh) -> Result<(), EspError> {
        scanout::calibrated(&mut self.state, mode == Refresh::SlowClear, None)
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

    fn fill_contiguous<I: IntoIterator<Item = Gray4>>(
        &mut self,
        area: &embedded_graphics::primitives::Rectangle,
        colors: I,
    ) -> Result<(), EspError> {
        let Point { x, y } = area.top_left;
        if area.size.height != 1
            || x < 0
            || y as u32 >= HEIGHT
            || area.size.width > WIDTH.saturating_sub(x as u32)
        {
            return self.draw_iter(area.points().zip(colors).map(|(p, c)| Pixel(p, c)));
        }
        // Slint delivers horizontal spans. Pack two pixels at a time without
        // calculating a Point or reading the old byte for every pixel.
        let frame = unsafe { slice::from_raw_parts_mut(self.state.pCurrent, FRAME_BYTES) };
        let mut pixels = colors.into_iter().take(area.size.width as usize);
        let mut offset = y as usize * gray4::ROW_BYTES + x as usize / 2;
        if x & 1 != 0
            && let Some(pixel) = pixels.next()
        {
            frame[offset] = (frame[offset] & 0xf0) | pixel.luma();
            offset += 1;
        }
        while let Some(first) = pixels.next() {
            let second = pixels
                .next()
                .map_or_else(|| frame[offset] & 15, |p| p.luma());
            frame[offset] = (first.luma() << 4) | second;
            offset += 1;
        }
        Ok(())
    }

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
        let frame = unsafe { slice::from_raw_parts(self.state.pCurrent, FRAME_BYTES) };
        let Some(mode) = self
            .refresh
            .next(&self.last, frame, update, self.interactive)
        else {
            return Ok(false);
        };
        let _guard = ready()?;
        let result = if mode.partial_passes().is_some() {
            self.fast(mode)
        } else {
            self.full(mode)
        };
        if let Err(error) = result {
            self.refresh.reset_history();
            self.last.clear();
            return Err(error);
        }
        // Only a completed transfer becomes the reference for the next diff.
        let frame = unsafe { slice::from_raw_parts(self.state.pCurrent, FRAME_BYTES) };
        self.last.clear();
        self.last.extend_from_slice(frame);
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
