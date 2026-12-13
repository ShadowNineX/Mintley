use std::{io, ptr};

use esp_idf_sys::{self as sys, EspError};

const UART: sys::uart_port_t = sys::uart_port_t_UART_NUM_0;

pub struct Console;

impl Console {
    pub fn open() -> Result<Self, EspError> {
        // UART0 is the configured ESP-IDF console. This task is its only RX reader.
        unsafe {
            EspError::convert(sys::uart_driver_install(
                UART,
                1024,
                0,
                0,
                ptr::null_mut(),
                0,
            ))?
        };
        Ok(Self)
    }

    pub fn poll(&self) -> io::Result<Option<u8>> {
        let mut byte = 0;
        // The driver can write at most one byte to this initialized buffer.
        match unsafe { sys::uart_read_bytes(UART, ptr::from_mut(&mut byte).cast(), 1, 1) } {
            0 => Ok(None),
            1 => Ok(Some(byte)),
            _ => Err(io::Error::other("could not read UART0")),
        }
    }
}
