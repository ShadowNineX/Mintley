//! Generate enrollment entropy locally so the simulator never logs a login code.
use std::io;

#[cfg(windows)]
pub fn random() -> io::Result<[u8; 16]> {
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptGenRandom(
            algorithm: *mut core::ffi::c_void,
            buffer: *mut u8,
            len: u32,
            flags: u32,
        ) -> i32;
    }
    const USE_SYSTEM_PREFERRED_RNG: u32 = 2;
    let mut bytes = [0u8; 16];
    // The system RNG requires a null algorithm and writes exactly len bytes.
    let status = unsafe {
        BCryptGenRandom(
            core::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status < 0 {
        Err(io::Error::other("System random source unavailable"))
    } else {
        Ok(bytes)
    }
}
#[cfg(unix)]
pub fn random() -> io::Result<[u8; 16]> {
    use io::Read;
    let mut bytes = [0u8; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes)
}
