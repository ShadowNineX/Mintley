mod commands;
pub(in crate::os) use commands::{CLEAR_SCREEN, names, take_apps_changed};
mod vfs;

use std::{
    alloc::{Layout, alloc},
    ffi::{CStr, c_char, c_int, c_void},
    io::{self, Write},
    mem::MaybeUninit,
    path::PathBuf,
    ptr, slice,
    sync::atomic::{AtomicPtr, AtomicU32, Ordering},
};

use esp_idf_sys as sys;

pub(crate) struct Session {
    state: MaybeUninit<sys::sh_state>,
    initialized: bool,
    cwd: vfs::Path,
    pub(super) interactive: bool,
    upload: std::cell::RefCell<mintley::os::package::Upload>,
    pub(super) password_for: std::cell::RefCell<Option<Vec<u8>>>,
}

// BreezyBox has shared pipeline state and its port callbacks lack a context
// parameter. This slot serializes commands and identifies the active session.
static ACTIVE: AtomicPtr<Session> = AtomicPtr::new(ptr::null_mut());
static TEMP_SEQUENCE: AtomicU32 = AtomicU32::new(0);

struct Output<'a> {
    writer: &'a mut dyn Write,
    failed: bool,
}

unsafe extern "C" fn write_console(context: *mut c_void, data: *const c_char, len: c_int) -> c_int {
    if len == 0 {
        return 0;
    }
    let output = unsafe { &mut *context.cast::<Output<'_>>() };
    if !output.failed && len > 0 {
        let bytes = unsafe { slice::from_raw_parts(data.cast(), len as usize) };
        if output.writer.write_all(bytes).is_ok() {
            return len;
        }
    }
    output.failed = true;
    vfs::set_errno(sys::EIO as c_int);
    -1
}

unsafe extern "C" fn empty_input(_: *mut c_void, _: *mut c_char, _: c_int) -> c_int {
    0
}

struct FileOutput(*mut sys::FILE);

impl Write for FileOutput {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let size = unsafe { sys::fwrite(data.as_ptr().cast(), 1, data.len() as u32, self.0) };
        if size == 0 && !data.is_empty() {
            Err(io::Error::last_os_error())
        } else {
            Ok(size as usize)
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        if unsafe { sys::fflush(self.0) } == 0 {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl Session {
    pub(super) fn complete(&self, line: &[u8]) -> mintley::os::completion::Matches {
        mintley::os::completion::complete(
            std::path::Path::new(mintley::os::filesystem::ROOT),
            self.cwd.name(),
            line,
            commands::names(),
        )
    }

    pub(crate) fn open() -> Option<Box<Self>> {
        let session = unsafe { alloc(Layout::new::<Self>()).cast::<Self>() };
        if session.is_null() {
            return None;
        }
        // Box::try_new is unstable. The fallible allocation above uses Box's
        // global allocator, so Box can take ownership of this initialized slot.
        unsafe {
            session.write(Self {
                state: MaybeUninit::zeroed(),
                initialized: false,
                cwd: vfs::Path::home(),
                interactive: false,
                upload: Default::default(),
                password_for: std::cell::RefCell::new(None),
            });
            Some(Box::from_raw(session))
        }
    }

    pub(crate) fn resolve(&self, path: &CStr) -> Option<PathBuf> {
        let resolved = self.cwd.normalize(path.to_bytes()).ok()?;
        std::str::from_utf8(resolved.physical().to_bytes())
            .ok()
            .map(PathBuf::from)
    }

    pub(crate) fn run(&mut self, line: &CStr, output: &mut impl Write) -> c_int {
        let session = ptr::from_mut(self);
        if ACTIVE
            .compare_exchange(
                ptr::null_mut(),
                session,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_err()
        {
            let _ = output.write_all(b"Shell is busy.\n");
            return 1;
        }

        let mut output = Output {
            writer: output,
            failed: false,
        };
        // BreezyBox and its callbacks use the active session only during this call.
        let status = unsafe { run_console(session, line.as_ptr(), &mut output) };
        ACTIVE.store(ptr::null_mut(), Ordering::Release);
        status
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if self.initialized {
            unsafe { sys::sh_state_free(self.state.as_mut_ptr()) };
        }
    }
}

unsafe fn run_console(
    session: *mut Session,
    line: *const c_char,
    output: &mut Output<'_>,
) -> c_int {
    let input = unsafe { sys::funopen(ptr::null(), Some(empty_input), None, None, None) };
    if input.is_null() {
        return 1;
    }
    let console = unsafe {
        sys::funopen(
            ptr::from_mut(output).cast(),
            None,
            Some(write_console),
            None,
            None,
        )
    };
    if console.is_null() {
        unsafe { sys::fclose(input) };
        return 1;
    }

    let mut buffer = [0; 512];
    let libc = unsafe { sys::__getreent() };
    // Newlib stores these streams per FreeRTOS task. Each shell task changes
    // only its own streams, allowing UART and timer output to continue.
    unsafe {
        sys::setvbuf(
            console,
            buffer.as_mut_ptr(),
            sys::_IOFBF as c_int,
            buffer.len(),
        );
        let original = ((*libc)._stdin, (*libc)._stdout, (*libc)._stderr);
        ((*libc)._stdin, (*libc)._stdout, (*libc)._stderr) = (input, console, console);
        let state = ptr::addr_of_mut!((*session).state).cast::<sys::sh_state>();
        if !(*session).initialized {
            sys::sh_state_init(state);
            (*session).initialized = true;
        }

        let status = sys::sh_run_string(state, line);
        (*state).exiting = 0;
        ((*libc)._stdin, (*libc)._stdout, (*libc)._stderr) = original;
        sys::fclose(input);
        if sys::fclose(console) != 0 || output.failed {
            1
        } else {
            status
        }
    }
}

fn cwd() -> vfs::Path {
    let session = ACTIVE.load(Ordering::Acquire);
    if session.is_null() {
        vfs::Path::home()
    } else {
        unsafe { (*session).cwd }
    }
}

#[unsafe(no_mangle)]
extern "C" fn breezybox_cwd() -> *const c_char {
    let session = ACTIVE.load(Ordering::Acquire);
    if session.is_null() {
        mintley::os::filesystem::HOME.as_ptr()
    } else {
        unsafe { (*session).cwd.as_ptr() }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn sh_port_getcwd(buffer: *mut c_char, size: c_int) {
    if size > 0 {
        let cwd = cwd();
        let bytes = cwd.bytes();
        let len = bytes.len().min(size as usize - 1);
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), buffer.cast(), len);
            *buffer.add(len) = 0;
        }
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn sh_port_chdir(path: *const c_char) -> c_int {
    let active = ACTIVE.load(Ordering::Acquire);
    let Some(path) = vfs::checked(unsafe { CStr::from_ptr(path) }) else {
        return -1;
    };
    // stat fills the structure only on success.
    let mut info = MaybeUninit::<sys::stat>::uninit();
    if active.is_null()
        || unsafe { sys::stat(path.physical().as_ptr(), info.as_mut_ptr()) } != 0
        || unsafe { info.assume_init() }.st_mode & sys::S_IFMT as sys::mode_t
            != sys::S_IFDIR as sys::mode_t
    {
        return -1;
    }
    unsafe { (*active).cwd = path };
    0
}

#[unsafe(no_mangle)]
unsafe extern "C" fn sh_port_tmpfile(_: c_int, buffer: *mut c_char, size: c_int) {
    if size <= 0 {
        return;
    }
    for _ in 0..64 {
        let sequence = TEMP_SEQUENCE
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        let length =
            unsafe { sys::snprintf(buffer, size as u32, c"/tmp/.sh-%08x".as_ptr(), sequence) };
        if length < 0 || length >= size {
            break;
        }
        let Some(path) = vfs::checked(unsafe { CStr::from_ptr(buffer) }) else {
            break;
        };
        let fd = unsafe {
            sys::open(
                path.physical().as_ptr(),
                (sys::O_CREAT | sys::O_EXCL | sys::O_WRONLY) as c_int,
                0o600 as c_int,
            )
        };
        if fd >= 0 {
            unsafe { sys::close(fd) };
            return;
        }
        if vfs::errno() != sys::EEXIST as c_int {
            break;
        }
    }
    unsafe { *buffer = 0 };
}

#[unsafe(no_mangle)]
unsafe extern "C" fn sh_port_run_external(
    argc: c_int,
    argv: *mut *mut c_char,
    found: *mut c_int,
) -> c_int {
    unsafe { *found = 0 };
    if argc <= 0 {
        return 127;
    }
    let session = ACTIVE.load(Ordering::Acquire);
    if session.is_null() {
        return 1;
    }
    // BreezyBox owns argv and its strings for this synchronous call.
    let entries = unsafe { slice::from_raw_parts(argv, argc as usize) };
    let stdout = unsafe { (*sys::__getreent())._stdout };
    match unsafe { commands::dispatch(session, entries, &mut FileOutput(stdout)) } {
        Some(status) => {
            unsafe { *found = 1 };
            status
        }
        None => 127,
    }
}
