//! TRMNL X internal I²C. FastEPD also looks up port 0 and retains its handle.

use esp_idf_sys::{self as sys, EspError};
use std::ptr;

const TIMEOUT_MS: i32 = 20;

// The board initializes devices in sequence. Keep the port for the lifetime
// of the OS, even when the last Rust device is dropped or reopened.
fn bus() -> Result<sys::i2c_master_bus_handle_t, EspError> {
    let mut handle = ptr::null_mut();
    let status = unsafe { sys::i2c_master_get_bus_handle(0, &mut handle) };
    if status == sys::ESP_ERR_INVALID_STATE as i32 {
        let mut config = sys::i2c_master_bus_config_t {
            i2c_port: 0,
            sda_io_num: sys::gpio_num_t_GPIO_NUM_39,
            scl_io_num: sys::gpio_num_t_GPIO_NUM_40,
            glitch_ignore_cnt: 7,
            ..Default::default()
        };
        config.__bindgen_anon_1.clk_source = sys::soc_periph_i2c_clk_src_t_I2C_CLK_SRC_DEFAULT;
        config.flags.set_enable_internal_pullup(1);
        EspError::convert(unsafe { sys::i2c_new_master_bus(&config, &mut handle) })?;
    } else {
        EspError::convert(status)?;
    }
    Ok(handle)
}

pub(crate) struct Device(sys::i2c_master_dev_handle_t);

impl Device {
    pub fn open(address: u16) -> Result<Self, EspError> {
        let port = bus()?;
        let config = sys::i2c_device_config_t {
            device_address: address,
            scl_speed_hz: 100_000,
            ..Default::default()
        };
        let mut handle = ptr::null_mut();
        EspError::convert(unsafe { sys::i2c_master_bus_add_device(port, &config, &mut handle) })?;
        Ok(Self(handle))
    }

    pub fn read<const N: usize>(&self, register: u8) -> Result<[u8; N], EspError> {
        let mut bytes = [0; N];
        EspError::convert(unsafe {
            sys::i2c_master_transmit_receive(
                self.0,
                &register,
                1,
                bytes.as_mut_ptr(),
                N,
                TIMEOUT_MS,
            )
        })?;
        Ok(bytes)
    }

    #[cfg(feature = "trmnl-x")]
    pub fn write(&self, bytes: &[u8]) -> Result<(), EspError> {
        EspError::convert(unsafe {
            sys::i2c_master_transmit(self.0, bytes.as_ptr(), bytes.len(), TIMEOUT_MS)
        })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { sys::i2c_master_bus_rm_device(self.0) };
    }
}
