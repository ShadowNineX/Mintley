use std::{
    ffi::{CStr, c_char, c_int},
    ptr, slice,
};

use esp_idf_sys as sys;

use mintley::os::filesystem::{self, HOME, PathError};
use std::ffi::CString;

#[derive(Clone, Copy)]
pub(super) struct Path {
    bytes: [u8; filesystem::MAX_PATH + 1],
    len: usize,
}

impl Path {
    pub(super) fn home() -> Self {
        Self::new(HOME.to_bytes())
    }

    fn new(name: &[u8]) -> Self {
        let mut bytes = [0; filesystem::MAX_PATH + 1];
        bytes[..name.len()].copy_from_slice(name);
        Self {
            bytes,
            len: name.len(),
        }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub(super) fn name(&self) -> &str {
        std::str::from_utf8(self.bytes()).expect("validated path")
    }

    pub(super) fn as_ptr(&self) -> *const c_char {
        self.bytes.as_ptr().cast()
    }

    pub(super) fn physical(&self) -> CString {
        let name = if self.name() == "/" { "" } else { self.name() };
        CString::new(format!("{}{name}", filesystem::ROOT)).expect("validated path")
    }

    pub(super) fn normalize(&self, path: &[u8]) -> Result<Self, c_int> {
        let path = std::str::from_utf8(path).map_err(|_| sys::EINVAL as c_int)?;
        filesystem::resolve(self.name(), path)
            .map(|name| Self::new(name.as_bytes()))
            .map_err(|error| match error {
                PathError::Empty => sys::ENOENT as c_int,
                PathError::Invalid => sys::EINVAL as c_int,
                PathError::TooLong => sys::ENAMETOOLONG as c_int,
            })
    }
}

pub(super) fn errno() -> c_int {
    unsafe { *sys::__errno() }
}

pub(super) fn set_errno(error: c_int) {
    unsafe { *sys::__errno() = error };
}

pub(super) fn checked(path: &CStr) -> Option<Path> {
    super::cwd()
        .normalize(path.to_bytes())
        .map_err(set_errno)
        .ok()
}

fn physical(path: &CStr, writing: bool) -> Option<CString> {
    let path = checked(path)?;
    if writing && !filesystem::writable(path.name()) {
        set_errno(sys::EACCES as c_int);
        return None;
    }
    Some(path.physical())
}

// BreezyBox has already provided a writable `size`-byte buffer. A failed
// resolution leaves an empty path for the file commands that ignore errors.
pub(super) unsafe fn resolve_into(
    cwd: &Path,
    path: &CStr,
    output: *mut c_char,
    size: usize,
) -> *mut c_char {
    match cwd.normalize(path.to_bytes()) {
        Ok(resolved) if resolved.len < size => {
            unsafe { ptr::copy_nonoverlapping(resolved.as_ptr(), output, resolved.len + 1) };
            return output;
        }
        Ok(_) => set_errno(sys::ENAMETOOLONG as c_int),
        Err(error) => set_errno(error),
    }
    if size != 0 {
        unsafe { *output = 0 };
    }
    ptr::null_mut()
}

#[unsafe(no_mangle)]
unsafe extern "C" fn breezybox_resolve_path(
    path: *const c_char,
    output: *mut c_char,
    size: usize,
) -> *mut c_char {
    unsafe { resolve_into(&super::cwd(), CStr::from_ptr(path), output, size) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_fopen(
    path: *const c_char,
    mode: *const c_char,
) -> *mut sys::FILE {
    let path = unsafe { CStr::from_ptr(path) };
    if path == c"/dev/null" {
        return unsafe { sys::fopen(path.as_ptr(), mode) };
    }
    let mode_bytes = unsafe { CStr::from_ptr(mode) }.to_bytes();
    let writing = mode_bytes.first() != Some(&b'r') || mode_bytes.contains(&b'+');
    physical(path, writing).map_or(ptr::null_mut(), |path| unsafe {
        sys::fopen(path.as_ptr(), mode)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_stat(path: *const c_char, info: *mut sys::stat) -> c_int {
    physical(unsafe { CStr::from_ptr(path) }, false)
        .map_or(-1, |path| unsafe { sys::stat(path.as_ptr(), info) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_opendir(path: *const c_char) -> *mut sys::DIR {
    physical(unsafe { CStr::from_ptr(path) }, false).map_or(ptr::null_mut(), |path| unsafe {
        sys::opendir(path.as_ptr())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_mkdir(path: *const c_char, mode: sys::mode_t) -> c_int {
    physical(unsafe { CStr::from_ptr(path) }, true)
        .map_or(-1, |path| unsafe { sys::mkdir(path.as_ptr(), mode) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_remove(path: *const c_char) -> c_int {
    physical(unsafe { CStr::from_ptr(path) }, true)
        .map_or(-1, |path| unsafe { sys::remove(path.as_ptr()) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_rmdir(path: *const c_char) -> c_int {
    physical(unsafe { CStr::from_ptr(path) }, true)
        .map_or(-1, |path| unsafe { sys::rmdir(path.as_ptr()) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_rename(from: *const c_char, to: *const c_char) -> c_int {
    let Some(from) = physical(unsafe { CStr::from_ptr(from) }, true) else {
        return -1;
    };
    let Some(to) = physical(unsafe { CStr::from_ptr(to) }, true) else {
        return -1;
    };
    unsafe { sys::rename(from.as_ptr(), to.as_ptr()) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_access(path: *const c_char, mode: c_int) -> c_int {
    physical(unsafe { CStr::from_ptr(path) }, false)
        .map_or(-1, |path| unsafe { sys::access(path.as_ptr(), mode) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_getenv(name: *const c_char) -> *mut c_char {
    match unsafe { CStr::from_ptr(name) }.to_bytes() {
        b"HOME" => HOME.as_ptr().cast_mut(),
        b"TMP" | b"TMPDIR" => c"/tmp".as_ptr().cast_mut(),
        b"PATH" => filesystem::SEARCH_PATH.as_ptr().cast_mut(),
        _ => ptr::null_mut(),
    }
}

// BreezyBox stores exported variables within its session. Its available
// commands have no native child environment to mirror them into.
#[unsafe(no_mangle)]
extern "C" fn mintley_shell_setenv(_: *const c_char, _: *const c_char, _: c_int) -> c_int {
    0
}

#[unsafe(no_mangle)]
extern "C" fn mintley_shell_unsetenv(_: *const c_char) -> c_int {
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_redir_apply(
    items: *const sys::sh_redir_rt,
    count: c_int,
    saved: *mut sys::sh_redir_saved,
) -> c_int {
    if count > 0 {
        let opened = unsafe { slice::from_raw_parts(items, count as usize) }
            .iter()
            .filter(|item| item.op != sys::sh_rd_op_SH_RD_DUP)
            .count();
        // The pinned BreezyBox sh_redir_saved can close eight opened streams.
        if opened > 8 {
            unsafe {
                sys::fputs(
                    c"sh: too many file redirections\n".as_ptr(),
                    (*sys::__getreent())._stderr,
                )
            };
            return -1;
        }
    }
    unsafe { sys::sh_redir_apply(items, count, saved) }
}

// wolfSSH's POSIX port always passes the mode parameter to open. Constrain
// path-based operations before the ESP-IDF VFS sees a physical name.
#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_sftp_open(name: *const c_char, flags: c_int, mode: c_int) -> c_int {
    let writing = flags
        & (sys::O_CREAT | sys::O_TRUNC | sys::O_APPEND | sys::O_WRONLY | sys::O_RDWR) as c_int
        != 0;
    physical(unsafe { CStr::from_ptr(name) }, writing)
        .map_or(-1, |path| unsafe { sys::open(path.as_ptr(), flags, mode) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_sftp_chmod(name: *const c_char, mode: sys::mode_t) -> c_int {
    physical(unsafe { CStr::from_ptr(name) }, true)
        .map_or(-1, |path| unsafe { sys::chmod(path.as_ptr(), mode) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_sftp_truncate(name: *const c_char, len: sys::off_t) -> c_int {
    physical(unsafe { CStr::from_ptr(name) }, true)
        .map_or(-1, |path| unsafe { sys::truncate(path.as_ptr(), len) })
}
