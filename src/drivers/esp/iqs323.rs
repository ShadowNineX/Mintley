//! TRMNL X IQS323. Stream samples while awake and request touch events in
//! light sleep. Gesture classification stays in the shared Rust input path.

use std::{
    thread,
    time::{Duration, Instant},
};

use esp_idf_sys::{self as sys, EspError};
use mintley::drivers::iqs323::{
    SNAPSHOT_LEN, STATUS_ATI_ACTIVE, STATUS_ATI_ERROR, STATUS_RESET, STATUS_UNRELIABLE, touch_mask,
};

use crate::drivers::i2c::Device;

const RDY: sys::gpio_num_t = sys::gpio_num_t_GPIO_NUM_3;
const PRODUCT: u8 = 0x00;
const STATUS: u8 = 0x10;
const CONTROL: u8 = 0xc0;
const ACK_RESET: u8 = 1;
const SW_RESET: u8 = 1 << 1;
const RE_ATI: u8 = 1 << 2;
const EVENT_MODE: u8 = 1 << 7;
const SETTINGS: &[&[u8]] = include!(concat!(env!("OUT_DIR"), "/iqs323_settings.rs"));

type Snapshot = [u8; SNAPSHOT_LEN];

pub struct Sensor {
    device: Device,
    wake_sample: Option<Snapshot>,
    needs_init: bool,
}

// The IDF I2C device handle is owned, has no task-local callbacks and uses
// synchronous transactions. The sampler mutex excludes polling during wake
// configuration and sleep. No concurrent access to this handle is permitted.
unsafe impl Send for Sensor {}

fn ready() -> bool {
    unsafe { sys::gpio_get_level(RDY) == 0 }
}

const INVALID_STATE: EspError =
    EspError::from_infallible::<{ sys::ESP_ERR_INVALID_STATE as i32 }>();
const TIMEOUT: EspError = EspError::from_infallible::<{ sys::ESP_ERR_TIMEOUT as i32 }>();

fn ready_input() -> Result<(), EspError> {
    EspError::convert(unsafe { sys::gpio_set_direction(RDY, sys::gpio_mode_t_GPIO_MODE_INPUT) })?;
    EspError::convert(unsafe {
        sys::gpio_set_pull_mode(RDY, sys::gpio_pull_mode_t_GPIO_PULLUP_ONLY)
    })
}

// RDY doubles as MCLR between communication windows. Only drive it low
// after product confirmation and a continuous high switchover interval.
fn reset_after_failure() -> Result<(), EspError> {
    let start = Instant::now();
    loop {
        if start.elapsed() >= Duration::from_millis(500) {
            return Err(TIMEOUT);
        }
        if !ready() {
            unsafe { sys::esp_rom_delay_us(150) };
            if !ready() {
                break;
            }
        }
        thread::sleep(Duration::from_millis(1));
    }

    EspError::convert(unsafe { sys::gpio_set_level(RDY, 0) })?;
    EspError::convert(unsafe {
        sys::gpio_set_direction(RDY, sys::gpio_mode_t_GPIO_MODE_OUTPUT_OD)
    })?;
    unsafe { sys::esp_rom_delay_us(500) };
    ready_input()?;
    thread::sleep(Duration::from_millis(150));
    Ok(())
}

impl Sensor {
    pub fn open() -> Result<Self, EspError> {
        ready_input()?;
        let mut sensor = Self {
            device: Device::open(0x44)?,
            wake_sample: None,
            needs_init: true,
        };
        sensor.initialize()?;
        Ok(sensor)
    }

    // Stock force_I2C_communication uses 0xff to request a window when RDY
    // is high. Only use it during setup or mode changes, never an idle poll.
    fn window(&self) -> Result<(), EspError> {
        // Give the preceding STOP time to close the old window.
        thread::sleep(Duration::from_millis(1));
        if !ready() {
            let request = self.device.write(&[0xff]);
            let start = Instant::now();
            while !ready() {
                if start.elapsed() >= Duration::from_millis(100) {
                    return Err(request.err().unwrap_or(TIMEOUT));
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
        Ok(())
    }

    fn read<const N: usize>(&self, register: u8) -> Result<[u8; N], EspError> {
        self.window()?;
        self.device.read(register)
    }

    fn control(&self) -> Result<[u8; 2], EspError> {
        let word = self.read(CONTROL)?;
        // An expired communication window can yield 0xee even with I²C ACK.
        // Never feed that response into the control register.
        if word == [0xee; 2] {
            return Err(INVALID_STATE);
        }
        Ok(word)
    }

    fn update_control(&self, set: u8, clear: u8) -> Result<(), EspError> {
        let [lo, hi] = self.control()?;
        self.window()?;
        self.device.write(&[CONTROL, (lo & !clear) | set, hi])
    }

    fn initialize(&mut self) -> Result<(), EspError> {
        self.needs_init = true;
        self.wake_sample = None;
        for attempt in 1..=3 {
            let product = u16::from_le_bytes(self.read(PRODUCT)?);
            if !matches!(product, 1106 | 1462) {
                return Err(EspError::from_infallible::<{ sys::ESP_ERR_NOT_FOUND as i32 }>());
            }
            match self.configure() {
                Ok(()) => break,
                Err(error) if attempt == 3 => return Err(error),
                Err(_) => reset_after_failure()?,
            }
        }
        self.needs_init = false;
        Ok(())
    }

    fn configure(&self) -> Result<(), EspError> {
        self.update_control(SW_RESET, 0)?;
        thread::sleep(Duration::from_millis(100));
        let [flags, _] = self.read(STATUS)?;
        if flags & STATUS_RESET == 0 {
            return Err(INVALID_STATE);
        }
        for packet in SETTINGS {
            self.window()?;
            self.device.write(packet)?;
        }
        self.update_control(ACK_RESET, 0)?;
        self.update_control(RE_ATI, 0)?;
        // The controller can suspend I²C during automatic tuning.
        let start = Instant::now();
        loop {
            if start.elapsed() >= Duration::from_secs(5) {
                return Err(TIMEOUT);
            }
            thread::sleep(Duration::from_millis(10));
            if !ready() {
                continue;
            }
            let [flags, _] = self.device.read(STATUS)?;
            if flags & STATUS_ATI_ACTIVE == 0 {
                if flags & (STATUS_RESET | STATUS_ATI_ERROR) != 0 {
                    return Err(INVALID_STATE);
                }
                break;
            }
        }
        self.event_mode(false)
    }

    fn event_mode(&self, enabled: bool) -> Result<(), EspError> {
        self.update_control(if enabled { EVENT_MODE } else { 0 }, EVENT_MODE)?;
        let [control, _] = self.control()?;
        if (control & EVENT_MODE != 0) != enabled {
            return Err(INVALID_STATE);
        }
        Ok(())
    }

    /// None means no new sample. A release must come from the sensor itself.
    pub fn poll(&mut self) -> Result<Option<Snapshot>, EspError> {
        if self.needs_init {
            self.initialize()?;
        }
        let sample: Snapshot = if let Some(sample) = self.wake_sample.take() {
            sample
        } else if ready() {
            self.device.read(STATUS)?
        } else {
            return Ok(None);
        };
        // Deliver the unreliable status first so the recognizer cancels
        // any in-flight gesture before the next poll recalibrates.
        self.needs_init = sample[0] & (STATUS_RESET | STATUS_ATI_ERROR) != 0;
        Ok(Some(sample))
    }

    /// Arm active-low light-sleep wake only after confirming the bar is idle.
    pub fn prepare_sleep(&mut self) -> Result<(), EspError> {
        if self.needs_init || self.wake_sample.is_some() {
            return Err(INVALID_STATE);
        }
        if let Err(error) = self.arm_wake() {
            self.resume()?;
            return Err(error);
        }
        Ok(())
    }

    fn arm_wake(&mut self) -> Result<(), EspError> {
        self.event_mode(true)?;
        let sample: Snapshot = self.read(STATUS)?;
        if sample[0] & STATUS_UNRELIABLE != 0 || touch_mask(sample[1]) != 0 {
            self.wake_sample = Some(sample);
            return Err(INVALID_STATE);
        }
        EspError::convert(unsafe {
            sys::gpio_wakeup_enable(RDY, sys::gpio_int_type_t_GPIO_INTR_LOW_LEVEL)
        })?;
        EspError::convert(unsafe { sys::esp_sleep_enable_gpio_wakeup() })?;
        thread::sleep(Duration::from_millis(1));
        if ready() {
            return Err(INVALID_STATE);
        }
        Ok(())
    }

    /// Call after IDF light sleep returns, including a rejected sleep attempt.
    pub fn resume(&mut self) -> Result<(), EspError> {
        let disarm = EspError::convert(unsafe { sys::gpio_wakeup_disable(RDY) });
        self.needs_init = true;
        if self.wake_sample.is_none() && ready() {
            self.wake_sample = Some(self.device.read(STATUS)?);
        }
        self.event_mode(false)?;
        self.needs_init = false;
        disarm
    }
}
