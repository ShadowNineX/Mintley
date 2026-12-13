use std::{
    ffi::{CStr, c_char, c_int},
    ptr, slice,
};

use esp_idf_sys as sys;

pub(super) const ROOT_CSTR: &CStr = c"/data/files";
const ROOT: &[u8] = ROOT_CSTR.to_bytes();
const PATH_SIZE: usize = 256;

#[derive(Clone, Copy)]
pub(super) struct Path {
    bytes: [u8; PATH_SIZE],
    len: usize,
}

impl Path {
    pub(super) fn root() -> Self {
        let mut bytes = [0; PATH_SIZE];
        bytes[..ROOT.len()].copy_from_slice(ROOT);
        Self {
            bytes,
            len: ROOT.len(),
        }
    }

    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }

    pub(super) fn as_ptr(&self) -> *const c_char {
        self.bytes.as_ptr().cast()
    }

    pub(super) fn normalize(&self, path: &[u8]) -> Result<Self, c_int> {
        if path.is_empty() {
            return Err(sys::ENOENT as c_int);
        }
        let (mut output, suffix) = if path == b"/" {
            return Ok(Self::root());
        } else if path[0] == b'/' {
            let suffix = path
                .strip_prefix(ROOT)
                .filter(|tail| tail.is_empty() || tail[0] == b'/')
                .ok_or(sys::EACCES as c_int)?;
            (Self::root(), suffix)
        } else {
            (*self, path)
        };

        for part in suffix.split(|byte| *byte == b'/') {
            match part {
                b"" | b"." => (),
                b".." => {
                    if output.len > ROOT.len() {
                        output.len = output
                            .bytes()
                            .iter()
                            .rposition(|byte| *byte == b'/')
                            .unwrap_or(ROOT.len());
                    }
                }
                _ => {
                    // FAT recognizes backslash as a separator and colon as drive syntax.
                    if part.contains(&b'\\') || part.contains(&b':') {
                        return Err(sys::EINVAL as c_int);
                    }
                    let end = output.len + 1 + part.len();
                    if end >= PATH_SIZE {
                        return Err(sys::ENAMETOOLONG as c_int);
                    }
                    output.bytes[output.len] = b'/';
                    output.bytes[output.len + 1..end].copy_from_slice(part);
                    output.len = end;
                }
            }
        }
        output.bytes[output.len] = 0;
        Ok(output)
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
    checked(path).map_or(ptr::null_mut(), |path| unsafe {
        sys::fopen(path.as_ptr(), mode)
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_stat(path: *const c_char, info: *mut sys::stat) -> c_int {
    checked(unsafe { CStr::from_ptr(path) })
        .map_or(-1, |path| unsafe { sys::stat(path.as_ptr(), info) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_opendir(path: *const c_char) -> *mut sys::DIR {
    checked(unsafe { CStr::from_ptr(path) }).map_or(ptr::null_mut(), |path| unsafe {
        sys::opendir(path.as_ptr())
    })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_mkdir(path: *const c_char, mode: sys::mode_t) -> c_int {
    let path = unsafe { CStr::from_ptr(path) };
    let bytes = path.to_bytes();
    // BreezyBox mkdir -p walks every absolute prefix. The parents of
    // the mounted shell directory already exist outside its allowed root.
    if !bytes.is_empty()
        && ROOT
            .strip_prefix(bytes)
            .is_some_and(|tail| tail.starts_with(b"/"))
    {
        return 0;
    }
    checked(path).map_or(-1, |path| unsafe { sys::mkdir(path.as_ptr(), mode) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_remove(path: *const c_char) -> c_int {
    checked(unsafe { CStr::from_ptr(path) })
        .map_or(-1, |path| unsafe { sys::remove(path.as_ptr()) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_rmdir(path: *const c_char) -> c_int {
    checked(unsafe { CStr::from_ptr(path) }).map_or(-1, |path| unsafe { sys::rmdir(path.as_ptr()) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_rename(from: *const c_char, to: *const c_char) -> c_int {
    let Some(from) = checked(unsafe { CStr::from_ptr(from) }) else {
        return -1;
    };
    let Some(to) = checked(unsafe { CStr::from_ptr(to) }) else {
        return -1;
    };
    unsafe { sys::rename(from.as_ptr(), to.as_ptr()) }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_access(path: *const c_char, mode: c_int) -> c_int {
    checked(unsafe { CStr::from_ptr(path) })
        .map_or(-1, |path| unsafe { sys::access(path.as_ptr(), mode) })
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_shell_getenv(name: *const c_char) -> *mut c_char {
    match unsafe { CStr::from_ptr(name) }.to_bytes() {
        b"HOME" | b"TMP" => ROOT_CSTR.as_ptr().cast_mut(),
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
