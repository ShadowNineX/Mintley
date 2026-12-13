//! The ESP-IDF FAT mount is shared for the lifetime of the firmware.
use esp_idf_sys::{self as sys, EspError};
use std::{error::Error, ffi::CStr, io, path::Path};

const DATA_ROOT: &CStr = c"/data";

const SECTOR_BYTES: usize = 4096;
#[cfg(not(feature = "trmnl-x"))]
const PARTITION_BYTES: usize = 1024 * 1024;
#[cfg(feature = "trmnl-x")]
const PARTITION_BYTES: usize = 9 * 1024 * 1024;
const PARTITION_LABEL: &CStr = c"apps";

pub struct Volume {
    _handle: sys::wl_handle_t,
}

impl Volume {
    #[cfg(feature = "trmnl-x")]
    pub fn validate_layout() -> io::Result<()> {
        data_partition().map(|_| ())
    }

    pub fn root(&self) -> &'static Path {
        Path::new(DATA_ROOT.to_str().expect("static ASCII mount path"))
    }

    pub fn capacity(&self) -> mintley::os::resources::Capacity {
        super::resources::storage(DATA_ROOT)
    }

    pub fn mount() -> Result<Self, Box<dyn Error>> {
        let partition = data_partition()?;
        let config = sys::esp_vfs_fat_mount_config_t {
            format_if_mount_failed: partition_is_blank(partition)?,
            max_files: 16,
            allocation_unit_size: 0,
            disk_status_check_enable: false,
            use_one_fat: false,
        };
        let mut handle = 0;
        unsafe {
            EspError::convert(sys::esp_vfs_fat_spiflash_mount_rw_wl(
                DATA_ROOT.as_ptr(),
                PARTITION_LABEL.as_ptr(),
                &config,
                &mut handle,
            ))?;
        }

        Ok(Self { _handle: handle })
    }
}

fn data_partition() -> io::Result<&'static sys::esp_partition_t> {
    // The partition descriptor and VFS path are valid for the lifetime of the app.
    let partition = unsafe {
        sys::esp_partition_find_first(
            sys::esp_partition_type_t_ESP_PARTITION_TYPE_DATA,
            sys::esp_partition_subtype_t_ESP_PARTITION_SUBTYPE_DATA_FAT,
            PARTITION_LABEL.as_ptr(),
        )
        .as_ref()
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "missing apps FAT partition"))?;
    if partition.size as usize != PARTITION_BYTES
        || partition.erase_size as usize != SECTOR_BYTES
        || partition.encrypted
        || partition.readonly
    {
        return Err(io::Error::other(
            "apps FAT partition has incompatible geometry or flags",
        ));
    }
    #[cfg(feature = "trmnl-x")]
    if partition.address != 0x610000 {
        return Err(io::Error::other("expected Mintley TRMNL X data partition"));
    }
    Ok(partition)
}

fn partition_is_blank(partition: &sys::esp_partition_t) -> Result<bool, EspError> {
    // Probe before mounting so recovering wear-level metadata cannot obscure blank detection.
    let mut bytes = vec![0_u8; SECTOR_BYTES];
    for offset in (0..PARTITION_BYTES).step_by(SECTOR_BYTES) {
        unsafe {
            EspError::convert(sys::esp_partition_read(
                partition,
                offset,
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            ))?;
        }
        if bytes.iter().any(|&byte| byte != 0xff) {
            return Ok(false);
        }
    }
    Ok(true)
}

pub fn crc32(bytes: &[u8]) -> u32 {
    if bytes.is_empty() {
        return 0;
    }
    // Both records and app images fit in u32, and the ROM routine reads the given slice.
    unsafe { sys::esp_rom_crc32_le(0, bytes.as_ptr(), bytes.len() as u32) }
}
