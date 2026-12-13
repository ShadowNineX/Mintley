//! UART0 belongs exclusively to the C5 on the X. Console output goes to USB.
use std::{
    ptr, thread,
    time::{Duration, Instant},
};

use esp_idf_sys::{self as sys, EspError};
use mintley::drivers::modem::{Error, Link, Port};

use crate::drivers::panel;

const UART: sys::uart_port_t = sys::uart_port_t_UART_NUM_0;
const TX: i32 = 43;
const RX: i32 = 44;
const RTS: i32 = 1;
const CTS: i32 = 2;

pub(super) struct Uart {
    deadline: Instant,
    buffer: [u8; 256],
    cursor: usize,
    length: usize,
}

impl Drop for Uart {
    fn drop(&mut self) {
        unsafe { sys::uart_driver_delete(UART) };
    }
}

fn configure() -> Result<Uart, EspError> {
    let config = sys::uart_config_t {
        baud_rate: 115_200,
        data_bits: sys::uart_word_length_t_UART_DATA_8_BITS,
        parity: sys::uart_parity_t_UART_PARITY_DISABLE,
        stop_bits: sys::uart_stop_bits_t_UART_STOP_BITS_1,
        __bindgen_anon_1: sys::uart_config_t__bindgen_ty_1 {
            source_clk: sys::soc_periph_uart_clk_src_legacy_t_UART_SCLK_DEFAULT,
        },
        ..Default::default()
    };
    unsafe {
        EspError::convert(sys::uart_param_config(UART, &config))?;
        EspError::convert(sys::uart_set_pin(UART, TX, RX, RTS, CTS))?;
        EspError::convert(sys::uart_driver_install(
            UART,
            8192,
            4096,
            0,
            ptr::null_mut(),
            0,
        ))?;
    }
    Ok(Uart {
        deadline: Instant::now(),
        buffer: [0; 256],
        cursor: 0,
        length: 0,
    })
}

pub(super) fn open() -> Result<Link<Uart>, Error> {
    panel::modem_reset().map_err(|_| Error::Io)?;
    let mut link = Link::new(configure().map_err(|_| Error::Io)?);
    thread::sleep(Duration::from_millis(100));
    unsafe { sys::uart_flush_input(UART) };
    // A cold C5 can still be booting at the first AT probe.
    if link.command(b"AT", 1, |_| {}).is_err() {
        link.simple(b"AT")?;
    }
    link.simple(b"ATE0")?;
    link.simple(b"AT+SYSSTORE=0")?;
    link.simple(b"AT+CWMODE=1,0")?;
    link.simple(b"AT+CWBANDMODE=3,0")?;
    link.simple(b"AT+UART_CUR=5000000,8,1,0,3")?;
    unsafe {
        EspError::convert(sys::uart_set_baudrate(UART, 5_000_000)).map_err(|_| Error::Io)?;
        EspError::convert(sys::uart_set_hw_flow_ctrl(
            UART,
            sys::uart_hw_flowcontrol_t_UART_HW_FLOWCTRL_CTS_RTS,
            120,
        ))
        .map_err(|_| Error::Io)?;
    }
    thread::sleep(Duration::from_millis(100));
    link.port.length = 0;
    link.port.cursor = 0;
    unsafe { sys::uart_flush_input(UART) };
    link.simple(b"AT")?;
    Ok(link)
}

impl Port for Uart {
    fn begin(&mut self, timeout_secs: u32) {
        self.deadline = Instant::now() + Duration::from_secs(timeout_secs.into());
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        // Every transfer fits the TX ring, and no new transfer is queued until
        // CTS allowed the previous one to finish. A dead modem cannot block forever.
        if bytes.len() > 2048 || Instant::now() >= self.deadline {
            return Err(Error::Timeout);
        }
        let sent = unsafe { sys::uart_write_bytes(UART, bytes.as_ptr().cast(), bytes.len()) };
        if sent != bytes.len() as i32 {
            return Err(Error::Io);
        }
        let ticks = self
            .deadline
            .saturating_duration_since(Instant::now())
            .as_millis()
            * u128::from(sys::CONFIG_FREERTOS_HZ)
            / 1000;
        EspError::convert(unsafe { sys::uart_wait_tx_done(UART, ticks as u32) })
            .map_err(|_| Error::Timeout)
    }

    fn read_exact(&mut self, mut bytes: &mut [u8]) -> Result<(), Error> {
        while !bytes.is_empty() {
            if self.cursor == self.length {
                if crate::drivers::wifi::cancelling_join() || Instant::now() >= self.deadline {
                    return Err(Error::Timeout);
                }
                let mut available = 0;
                EspError::convert(unsafe { sys::uart_get_buffered_data_len(UART, &mut available) })
                    .map_err(|_| Error::Io)?;
                let len = available.clamp(1, self.buffer.len());
                let n = unsafe {
                    sys::uart_read_bytes(UART, self.buffer.as_mut_ptr().cast(), len as u32, 1)
                };
                if n < 0 {
                    return Err(Error::Io);
                }
                if n == 0 {
                    continue;
                }
                self.cursor = 0;
                self.length = n as usize;
            }
            let n = bytes.len().min(self.length - self.cursor);
            bytes[..n].copy_from_slice(&self.buffer[self.cursor..self.cursor + n]);
            self.cursor += n;
            bytes = &mut bytes[n..];
        }
        Ok(())
    }
}
