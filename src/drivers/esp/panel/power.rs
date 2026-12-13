//! All calls run under the panel lock or during exclusive initialization.
use super::{IO_ERROR, check};
use esp_idf_sys::{self as sys, EspError, fastepd as epd};
use std::{ptr, thread::sleep, time::Duration};

const EXPANDER: u8 = 0x20;
const TPS65185: u8 = 0x68;
const C5_ENABLE: u8 = 6;
const PANEL_OUTPUTS: u8 = 0b0011_1011; // expander pins 8, 9, 11, 12, 13
const TIMEOUT: EspError = EspError::from_infallible::<{ sys::ESP_ERR_TIMEOUT as i32 }>();

pub(super) fn prepare() -> Result<(), EspError> {
    let mut bus = ptr::null_mut();
    // Only attach to the existing shared bus. Probe before enabling any outputs.
    unsafe {
        EspError::convert(sys::i2c_master_get_bus_handle(0, &mut bus))?;
        EspError::convert(sys::i2c_master_probe(bus, EXPANDER as u16, 50))?;
        check(epd::bbepI2CInit(39, 40, 0))?;
    }
    // Preload low before FastEPD switches the power pins to output mode.
    write(EXPANDER, [2, 0, 0])
}

pub(super) fn configure() -> Result<(), EspError> {
    // Stock config_tca95535_pins_for_lp. Keep OTG, C5 and panel power low.
    for pin in [0, 2, 3, 4, 5, 7, 10, 14, 15] {
        unsafe { epd::bbepPCA9535PinMode(pin, epd::INPUT as u8) };
    }
    for pin in [1, C5_ENABLE, 8, 9, 11, 12, 13] {
        unsafe {
            epd::bbepPCA9535DigitalWrite(pin, 0);
            epd::bbepPCA9535PinMode(pin, epd::OUTPUT as u8);
        }
    }
    // FastEPD's GPIO calls are void, so verify both direction registers.
    if read(EXPANDER, 6)? != 0xbd || read(EXPANDER, 7)? != !PANEL_OUTPUTS {
        return Err(IO_ERROR);
    }
    Ok(())
}

pub(super) fn modem_enabled(enable: bool) -> Result<(), EspError> {
    unsafe { epd::bbepPCA9535DigitalWrite(C5_ENABLE, enable as u8) };
    if (read(EXPANDER, 2)? & (1 << C5_ENABLE) != 0) != enable {
        return Err(IO_ERROR);
    }
    Ok(())
}

pub(super) fn reset_modem() -> Result<(), EspError> {
    modem_enabled(false)?;
    sleep(Duration::from_millis(50));
    // Release SPI_BOOT and USB_BOOT for normal AT firmware startup.
    for pin in [4, 5] {
        unsafe { epd::bbepPCA9535PinMode(pin, epd::INPUT as u8) };
    }
    sleep(Duration::from_millis(50));
    modem_enabled(true)
}

/// The pinned EPDiyV7EinkPower spins indefinitely on expander pin 14.
/// Preserve its sequence with bounded polls and checked I2C operations.
pub(super) fn on(state: &mut epd::FASTEPDSTATE) -> Result<(), EspError> {
    // Mark power requested before touching the first pin, so the upstream
    // shutdown callback also runs on partial startup and timeout.
    state.pwr_on = 1;
    unsafe {
        EspError::convert(sys::gpio_set_level(state.panelDef.ioSPV as _, 1))?;
        for pin in [8, 9, 13, 11, 12] {
            epd::bbepPCA9535DigitalWrite(pin, 1);
        }
        sys::vTaskDelay(3);
    }
    if read(EXPANDER, 3)? & PANEL_OUTPUTS != PANEL_OUTPUTS {
        return Err(IO_ERROR);
    }
    wait_for(EXPANDER, 1, 1 << (state.panelDef.ioPWR_Good - 8))?;
    write(TPS65185, [epd::TPS_REG_ENABLE as u8, 0x3f])?;
    let [low, high] = ((state.iVCOM / -10) as u16).to_le_bytes();
    write(TPS65185, [3, low, high])?;
    wait_for(TPS65185, epd::TPS_REG_PG as u8, 0xfa)
}

pub(super) fn off(state: &mut epd::FASTEPDSTATE) -> Result<(), EspError> {
    if state.pwr_on != 0 {
        check(unsafe { epd::bbepEinkPower(state, 0) })?;
    }
    if read(EXPANDER, 3)? & PANEL_OUTPUTS != 0 {
        // A failed latch write can leave outputs asserted even though the
        // driver has reset its cached flag. Retry the shutdown sequence.
        state.pwr_on = 1;
        check(unsafe { epd::bbepEinkPower(state, 0) })?;
        if read(EXPANDER, 3)? & PANEL_OUTPUTS != 0 {
            return Err(IO_ERROR);
        }
    }
    Ok(())
}

fn wait_for(address: u8, register: u8, mask: u8) -> Result<(), EspError> {
    for _ in 0..400 {
        if read(address, register)? & mask == mask {
            return Ok(());
        }
        unsafe { sys::vTaskDelay(1) };
    }
    Err(TIMEOUT)
}

// FastEPD's combined register helper discards both transaction results.
// The IDF implementations of its separate helpers return 1 on success.
fn read(address: u8, register: u8) -> Result<u8, EspError> {
    write(address, [register])?;
    let mut value = 0;
    if unsafe { epd::bbepI2CRead(address, &mut value, 1) } != 1 {
        return Err(IO_ERROR);
    }
    Ok(value)
}

fn write<const N: usize>(address: u8, mut bytes: [u8; N]) -> Result<(), EspError> {
    if unsafe { epd::bbepI2CWrite(address, bytes.as_mut_ptr(), N as i32) } != 1 {
        return Err(IO_ERROR);
    }
    Ok(())
}
