use std::ffi::CStr;

use esp_idf_sys::{self as sys, EspError};

pub struct Nvs(sys::nvs_handle_t);

impl Nvs {
    pub fn init() -> Result<(), EspError> {
        EspError::convert(unsafe { sys::nvs_flash_init() })
    }

    pub fn open(namespace: &CStr) -> Result<Self, EspError> {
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

    pub fn read_blob(&self, key: &CStr, buffer: &mut [u8]) -> Result<Option<usize>, EspError> {
        let mut len = buffer.len();
        let status = unsafe {
            sys::nvs_get_blob(self.0, key.as_ptr(), buffer.as_mut_ptr().cast(), &mut len)
        };
        read_status(status, len)
    }

    pub fn write_blob(&self, key: &CStr, bytes: &[u8]) -> Result<(), EspError> {
        let status =
            unsafe { sys::nvs_set_blob(self.0, key.as_ptr(), bytes.as_ptr().cast(), bytes.len()) };
        self.write_status(status)
    }

    pub fn read_u8(&self, key: &CStr) -> Result<Option<u8>, EspError> {
        let mut value = 0;
        let status = unsafe { sys::nvs_get_u8(self.0, key.as_ptr(), &mut value) };
        read_status(status, value)
    }

    pub fn write_u8(&self, key: &CStr, value: u8) -> Result<(), EspError> {
        self.write_status(unsafe { sys::nvs_set_u8(self.0, key.as_ptr(), value) })
    }

    pub fn read_u32(&self, key: &CStr) -> Result<Option<u32>, EspError> {
        let mut value = 0;
        let status = unsafe { sys::nvs_get_u32(self.0, key.as_ptr(), &mut value) };
        read_status(status, value)
    }

    pub fn write_u32(&self, key: &CStr, value: u32) -> Result<(), EspError> {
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
