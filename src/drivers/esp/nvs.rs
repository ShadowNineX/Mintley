use mintley::os::preferences::{Backend, Format};
use std::{
    ffi::{CStr, CString},
    io,
};

use esp_idf_sys::{self as sys, EspError};

pub struct Nvs(sys::nvs_handle_t);

impl Nvs {
    pub fn init() -> Result<(), EspError> {
        EspError::convert(unsafe { sys::nvs_flash_init() })
    }

    fn open(namespace: &CStr) -> Result<Self, EspError> {
        let mut handle = 0;
        EspError::convert(unsafe {
            sys::nvs_open(
                namespace.as_ptr(),
                sys::nvs_open_mode_t_NVS_READWRITE,
                &mut handle,
            )
        })?;
        Ok(Self(handle))
    }

    fn read_blob(&self, key: &CStr, buffer: &mut [u8]) -> Result<Option<usize>, EspError> {
        let mut len = buffer.len();
        let status = unsafe {
            sys::nvs_get_blob(self.0, key.as_ptr(), buffer.as_mut_ptr().cast(), &mut len)
        };
        read_status(status, len)
    }

    fn write_blob(&self, key: &CStr, bytes: &[u8]) -> Result<(), EspError> {
        let status =
            unsafe { sys::nvs_set_blob(self.0, key.as_ptr(), bytes.as_ptr().cast(), bytes.len()) };
        self.write_status(status)
    }

    fn erase(&self, key: &CStr) -> Result<(), EspError> {
        let status = unsafe { sys::nvs_erase_key(self.0, key.as_ptr()) };
        if status == sys::ESP_ERR_NVS_NOT_FOUND as i32 {
            return Ok(());
        }
        self.write_status(status)
    }

    fn read_u8(&self, key: &CStr) -> Result<Option<u8>, EspError> {
        let mut value = 0;
        let status = unsafe { sys::nvs_get_u8(self.0, key.as_ptr(), &mut value) };
        read_status(status, value)
    }

    fn write_u8(&self, key: &CStr, value: u8) -> Result<(), EspError> {
        self.write_status(unsafe { sys::nvs_set_u8(self.0, key.as_ptr(), value) })
    }

    fn read_u32(&self, key: &CStr) -> Result<Option<u32>, EspError> {
        let mut value = 0;
        let status = unsafe { sys::nvs_get_u32(self.0, key.as_ptr(), &mut value) };
        read_status(status, value)
    }

    fn write_u32(&self, key: &CStr, value: u32) -> Result<(), EspError> {
        self.write_status(unsafe { sys::nvs_set_u32(self.0, key.as_ptr(), value) })
    }

    fn write_status(&self, status: i32) -> Result<(), EspError> {
        EspError::convert(status)?;
        EspError::convert(unsafe { sys::nvs_commit(self.0) })
    }
}

impl Drop for Nvs {
    fn drop(&mut self) {
        unsafe { sys::nvs_close(self.0) }
    }
}

fn read_status<T>(status: i32, value: T) -> Result<Option<T>, EspError> {
    if status == sys::ESP_ERR_NVS_NOT_FOUND as i32 {
        return Ok(None);
    }
    EspError::convert(status)?;
    Ok(Some(value))
}

fn name(value: &str) -> io::Result<CString> {
    if !(1..=15).contains(&value.len()) || !value.is_ascii() {
        return Err(io::Error::other("Invalid preference name"));
    }
    CString::new(value).map_err(io::Error::other)
}

impl Backend for Nvs {
    fn open(namespace: &str) -> io::Result<Self> {
        Nvs::open(&name(namespace)?).map_err(io::Error::other)
    }

    fn read(&self, key: &str, format: Format, output: &mut [u8]) -> io::Result<Option<usize>> {
        let key = name(key)?;
        match (format, output) {
            (Format::Bytes, bytes) => self.read_blob(&key, bytes),
            (Format::Byte, [byte]) => self.read_u8(&key).map(|v| {
                v.map(|value| {
                    *byte = value;
                    1
                })
            }),
            (Format::Number, bytes) if bytes.len() == 4 => self.read_u32(&key).map(|v| {
                v.map(|value| {
                    bytes.copy_from_slice(&value.to_le_bytes());
                    4
                })
            }),
            _ => return Err(io::Error::other("Invalid preference size")),
        }
        .map_err(io::Error::other)
    }

    fn write(&self, key: &str, format: Format, bytes: &[u8]) -> io::Result<()> {
        let key = name(key)?;
        match (format, bytes) {
            (Format::Bytes, value) => self.write_blob(&key, value),
            (Format::Byte, [byte]) => self.write_u8(&key, *byte),
            (Format::Number, value) if value.len() == 4 => {
                self.write_u32(&key, u32::from_le_bytes(value.try_into().unwrap()))
            }
            _ => return Err(io::Error::other("Invalid preference size")),
        }
        .map_err(io::Error::other)
    }

    fn remove(&self, key: &str) -> io::Result<()> {
        self.erase(&name(key)?).map_err(io::Error::other)
    }
}
