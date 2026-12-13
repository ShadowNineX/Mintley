//! TRMNL X panel and the I/O expander shared with its ESP32-C5.

mod power;

use embedded_graphics::{
    pixelcolor::{Gray4, GrayColor},
    prelude::*,
};
use esp_idf_sys::{self as sys, EspError, fastepd as epd};
use mintley::drivers::display::{
    DisplayDriver, FrameUpdate, GRAY_PASSES, HEIGHT, PARTIAL_PASSES, Refresh, RefreshPolicy, WIDTH,
    gray4::{self, FRAME_BYTES, MASK_BYTES},
};
use std::{ptr, slice, sync::Mutex};

const IO_ERROR: EspError = EspError::from_infallible::<{ sys::ESP_FAIL }>();
const INVALID_STATE: EspError =
    EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>();
const NO_MEMORY: EspError = EspError::from_infallible::<{ sys::ESP_ERR_NO_MEM as i32 }>();
const GRAY_TABLE: &[u8; 16 * GRAY_PASSES as usize] =
    include_bytes!(concat!(env!("OUT_DIR"), "/graytable.bin"));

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
            || state.panelDef.bus_width != 16
            || state.panelDef.ioPWR_Good != 14
        {
            return Err(INVALID_STATE);
        }
        state.iPartialPasses = PARTIAL_PASSES.into();
        state.iFullPasses = 3;
        check(unsafe { epd::bbepSetMode(state, epd::BB_MODE_4BPP as i32) })?;
        // FastEPD retains the pointer. The stock X table lives for all of boot.
        check(unsafe { epd::bbepSetCustomMatrix(state, GRAY_TABLE.as_ptr(), GRAY_TABLE.len()) })?;
        // Initialize both nibbles before any single-pixel writes can read them.
        unsafe { state.pCurrent.write_bytes(0xff, FRAME_BYTES) };
        power::configure()?;
        // FastEPD's pPrevious is inside pCurrent in 4-bit mode. Keep our
        // own last frame and reuse it as scratch while the panel is busy.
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

    pub fn settle(&mut self) -> Result<(), EspError> {
        if let Some(mode) = self.refresh.settle() {
            let _guard = ready()?;
            self.full(mode)?;
        }
        Ok(())
    }

    fn fast(&mut self) -> Result<(), EspError> {
        let state = &mut self.state;
        let frame = unsafe { slice::from_raw_parts(state.pCurrent, FRAME_BYTES) };
        let planes = unsafe { slice::from_raw_parts_mut(state.pTemp, MASK_BYTES * 2) };
        if !gray4::preview(&self.last, frame, planes) {
            return Ok(());
        }
        // FastEPD uses pTemp for its transition LUT. Reuse the old frame
        // for its simultaneous old/new planes, retaining pCurrent at 4 bpp.
        self.last[..planes.len()].copy_from_slice(planes);
        let result = power::on(state).and_then(|()| {
            let mut view = *state;
            view.mode = epd::BB_MODE_1BPP as u8;
            view.prev_mode = view.mode;
            let (before, after) = self.last.split_at_mut(MASK_BYTES);
            view.pPrevious = before.as_mut_ptr();
            view.pCurrent = after.as_mut_ptr();
            check(unsafe { epd::bbepPartialUpdate(&mut view, true, 0, HEIGHT as i32 - 1) })
        });
        result.and(power::off(state))
    }

    fn full(&mut self, mode: Refresh) -> Result<(), EspError> {
        // Use the stock full black/white clean when a preview settles.
        // A selective erase left the old Settings list visible on the X.
        let clear = if mode == Refresh::SlowClear {
            epd::CLEAR_SLOW
        } else {
            epd::CLEAR_FAST
        };
        let state = &mut self.state;
        let result = power::on(state).and_then(|()| {
            check(unsafe { epd::bbepFullUpdate(state, clear as i32, false, ptr::null_mut()) })
        });
        result.and(power::off(state))?;
        Ok(())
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
        let result = if mode == Refresh::Partial {
            self.fast()
        } else {
            self.full(mode)
        };
        if let Err(error) = result {
            self.refresh = RefreshPolicy::default();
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
