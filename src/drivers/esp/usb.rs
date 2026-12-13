//! Optional local provisioning over the S3 USB Serial/JTAG console.
//! Never wait for a host, and never take ownership of the modem UART.
use esp_idf_sys as sys;
use std::io;

// A build with the emulator sdkconfig must fail before it can touch UART0.
const _: () = assert!(sys::CONFIG_ESP_CONSOLE_USB_SERIAL_JTAG == 1);

pub struct Console;

/// ESP-IDF monitors USB start-of-frame packets. Power from a charger alone
/// does not count as a host. Manual light sleep can strand an enumerated COM
/// port on Windows even after the touchbar wakes the rest of the board.
pub fn host_connected() -> bool {
    unsafe { sys::usb_serial_jtag_is_connected() }
}

/// ESP-IDF uses the S3 RTC download latch before a software restart.
/// This is volatile. No eFuse, flash sector or OTA selection is changed.
pub fn enter_flash_mode() -> ! {
    let download = sys::RTC_CNTL_FORCE_DOWNLOAD_BOOT_V << sys::RTC_CNTL_FORCE_DOWNLOAD_BOOT_S;
    unsafe {
        std::ptr::write_volatile(sys::RTC_CNTL_OPTION1_REG as *mut u32, download);
        sys::esp_restart()
    }
}

impl Console {
    pub fn open() -> io::Result<Self> {
        // The default console can print boot logs without a receive ring.
        // Install it once, before the board starts polling or opens a shell.
        if !unsafe { sys::usb_serial_jtag_is_driver_installed() } {
            let mut config = sys::usb_serial_jtag_driver_config_t {
                tx_buffer_size: 1024,
                rx_buffer_size: 2048,
            };
            sys::EspError::convert(unsafe { sys::usb_serial_jtag_driver_install(&mut config) })
                .map_err(io::Error::other)?;
            unsafe { sys::esp_vfs_usb_serial_jtag_use_driver() };
        }
        Ok(Self)
    }

    pub fn read(&self, bytes: &mut [u8]) -> usize {
        // No VFS line buffering. The poller and terminal take turns owning RX.
        let count = unsafe {
            sys::usb_serial_jtag_read_bytes(bytes.as_mut_ptr().cast(), bytes.len() as u32, 0)
        };
        count.max(0) as usize
    }

    pub fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        let count =
            unsafe { sys::usb_serial_jtag_write_bytes(bytes.as_ptr().cast(), bytes.len(), 10) };
        if count <= 0 && !bytes.is_empty() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(count.max(0) as usize)
    }
}
