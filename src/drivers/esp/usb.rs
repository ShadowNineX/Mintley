//! Optional local provisioning over the S3 USB Serial/JTAG console.
//! Never wait for a host, and never take ownership of the modem UART.
use esp_idf_sys as sys;
use std::io;

// A build with the emulator sdkconfig must fail before it can touch UART0.
const _: () = assert!(sys::CONFIG_ESP_CONSOLE_USB_SERIAL_JTAG == 1);

pub struct Console;

impl Console {
    pub fn open() -> io::Result<Self> {
        // ESP-IDF maps stdin to the VFS device selected by sdkconfig.
        if unsafe { sys::fcntl(0, sys::F_SETFL as i32, sys::O_NONBLOCK as i32) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self)
    }

    pub fn read(&self, bytes: &mut [u8]) -> usize {
        let count = unsafe { sys::read(0, bytes.as_mut_ptr().cast(), bytes.len()) };
        count.max(0) as usize
    }
}
