use std::{
    ffi::{CStr, c_char, c_int},
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    os::fd::AsRawFd,
    ptr::{self, NonNull},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use esp_idf_sys::{
    self as sys,
    wolf::{self, *},
};
use wolf::{
    WS_ErrorCodes_WS_BAD_FILE_E as WS_BAD_FILE, WS_ErrorCodes_WS_CHAN_RXD as WS_CHANNEL_DATA,
    WS_ErrorCodes_WS_PERMISSIONS as WS_PERMISSIONS, WS_ErrorCodes_WS_REKEYING as WS_REKEYING,
    WS_ErrorCodes_WS_SFTP_COMPLETE as WS_SFTP_COMPLETE, WS_ErrorCodes_WS_SUCCESS as WS_SUCCESS,
    WS_ErrorCodes_WS_WANT_READ as WS_WANT_READ, WS_ErrorCodes_WS_WANT_WRITE as WS_WANT_WRITE,
    WS_ErrorCodes_WS_WINDOW_FULL as WS_WINDOW_FULL, WS_SessionType_WOLFSSH_SESSION_EXEC as WS_EXEC,
    WS_SessionType_WOLFSSH_SESSION_SHELL as WS_SHELL,
    WS_SessionType_WOLFSSH_SESSION_TERMINAL as WS_TERMINAL,
};

use super::super::terminal::{self, COMMAND_LIMIT, IDLE_TIMEOUT, OUTPUT_LIMIT};
use super::super::{reboot, shell::Session};
use super::keys::{self, AuthorizedKey};

use mintley::os::filesystem::HOME;
const IO_TIMEOUT: Duration = Duration::from_secs(1);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

static ACTIVE: AtomicBool = AtomicBool::new(false);
static STOP: AtomicBool = AtomicBool::new(false);

pub(super) fn active() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

pub(super) fn start(port: u16) -> io::Result<()> {
    if ACTIVE.swap(true, Ordering::AcqRel) {
        return Err(io::Error::other("SSH is already running"));
    }
    STOP.store(false, Ordering::Release);
    let active = ActiveServer;
    thread::Builder::new()
        .name("mintley-ssh".into())
        // Package installs and app launches can inflate gzip on this thread.
        .stack_size(32 * 1024)
        .spawn(move || {
            let result = listen(port);
            if let Err(reason) = result {
                println!("MINTLEY SSH ERROR {reason}");
            }
            super::finished(result.err(), active);
        })?;
    Ok(())
}

pub(super) fn stop() {
    super::password::stop_setup(|| STOP.store(true, Ordering::Release));
}

pub(super) fn stopping() -> bool {
    STOP.load(Ordering::Acquire)
}

pub(super) struct ActiveServer;

impl Drop for ActiveServer {
    fn drop(&mut self) {
        ACTIVE.store(false, Ordering::Release);
    }
}

struct Wolf;

impl Wolf {
    fn new() -> Result<Self, &'static str> {
        check(unsafe { wolfSSH_Init() }, "init")?;
        Ok(Self)
    }
}

impl Drop for Wolf {
    fn drop(&mut self) {
        unsafe { wolfSSH_Cleanup() };
    }
}

struct Server<'a> {
    context: NonNull<WOLFSSH_CTX>,
    key: &'a AuthorizedKey,
}

impl<'a> Server<'a> {
    fn new(_: &'a Wolf, key: &'a AuthorizedKey) -> Result<Self, &'static str> {
        let context = unsafe {
            wolfSSH_CTX_new(
                WS_EndpointTypes_WOLFSSH_ENDPOINT_SERVER as u8,
                ptr::null_mut(),
            )
        };
        let server = Self {
            context: NonNull::new(context).ok_or("context")?,
            key,
        };
        keys::load_host_key(server.context).map_err(|_| "host-key")?;
        unsafe {
            check(
                wolfSSH_CTX_SetWindowPacketSize(context, 16 * 1024, 8 * 1024),
                "channel",
            )?;
            wolfSSH_SetUserAuth(context, Some(keys::authenticate));
            wolfSSH_SetUserAuthTypes(context, Some(keys::allowed_methods));
        }
        Ok(server)
    }

    fn serve(&self, stream: &mut TcpStream) {
        if stream.set_nonblocking(false).is_err()
            || stream.set_read_timeout(Some(IO_TIMEOUT)).is_err()
            || stream.set_write_timeout(Some(IO_TIMEOUT)).is_err()
        {
            return;
        }
        if let Some(mut channel) = Channel::new(self, stream) {
            // The one-time setup marker belongs only to this handshake.
            let _ = super::password::take_setup_login();
            let status = channel.accept();
            let setup_login = super::password::take_setup_login();
            match status {
                WS_SUCCESS if setup_login && !stopping() => {
                    let kind = unsafe { wolfSSH_GetSessionType(channel.ssh.as_ptr()) };
                    if matches!(kind, WS_SHELL | WS_TERMINAL) {
                        let _ = terminal::run_setup(&mut channel);
                    }
                }
                WS_SFTP_COMPLETE if !setup_login && !stopping() => channel.sftp(),
                WS_SUCCESS if !setup_login && !stopping() => channel.run_command(),
                _ => (),
            }
            if setup_login {
                super::password::clear_setup();
                // A consumed code is no longer a credential. Never keep a
                // listener alive when setup ended without a persistent one.
                if AuthorizedKey::load().is_err() {
                    STOP.store(true, Ordering::Release);
                }
            }
        }
        // Drain client teardown before closing, so queued output and the SSH
        // exit status are delivered without a TCP reset.
        if stream.shutdown(Shutdown::Write).is_ok() {
            let deadline = Instant::now() + IO_TIMEOUT;
            let mut pending = [0; 128];
            while Instant::now() < deadline
                && stream.read(&mut pending).is_ok_and(|count| count > 0)
            {}
        }
    }
}

impl Drop for Server<'_> {
    fn drop(&mut self) {
        unsafe { wolfSSH_CTX_free(self.context.as_ptr()) };
    }
}

fn listen(port: u16) -> Result<(), &'static str> {
    let wolf = Wolf::new()?;
    let authorized = AuthorizedKey::load()?;
    let server = Server::new(&wolf, &authorized)?;
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).map_err(|_| "listen")?;
    listener.set_nonblocking(true).map_err(|_| "listen")?;
    if stopping() {
        return Ok(());
    }
    super::ready();
    if stopping() {
        return Ok(());
    }
    println!("MINTLEY SSH READY {port}");
    let mut readiness = sys::pollfd {
        fd: listener.as_raw_fd(),
        events: sys::POLLIN as _,
        revents: 0,
    };
    while !stopping() && reboot::pending().is_none() {
        let ready = unsafe { sys::lwip_poll(&mut readiness, 1, IO_TIMEOUT.as_millis() as c_int) };
        if ready < 0 && io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            return Err("listen");
        }
        if ready > 0 && !stopping() && reboot::pending().is_none() {
            match listener.accept() {
                Ok((mut stream, _)) => server.serve(&mut stream),
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                    ) =>
                {
                    ()
                }
                Err(_) => return Err("listen"),
            }
        }
    }
    println!("MINTLEY SSH STOPPED");
    Ok(())
}

fn check(status: c_int, reason: &'static str) -> Result<(), &'static str> {
    if status == WS_SUCCESS {
        Ok(())
    } else {
        Err(reason)
    }
}

fn retryable(status: c_int) -> bool {
    matches!(
        status,
        WS_WANT_READ | WS_WANT_WRITE | WS_REKEYING | WS_WINDOW_FULL
    )
}

pub(super) struct Channel<'a> {
    ssh: NonNull<wolf::WOLFSSH>,
    budget: usize,
    _server: &'a Server<'a>,
    _stream: &'a TcpStream,
}

impl<'a> Channel<'a> {
    fn new(server: &'a Server<'a>, stream: &'a TcpStream) -> Option<Self> {
        let ssh = NonNull::new(unsafe { wolfSSH_new(server.context.as_ptr()) })?;
        let channel = Self {
            ssh,
            budget: OUTPUT_LIMIT,
            _server: server,
            _stream: stream,
        };
        let ssh = ssh.as_ptr();
        unsafe {
            wolfSSH_SetUserAuthCtx(ssh, ptr::from_ref(server.key).cast_mut().cast());
            check(wolfSSH_set_fd(ssh, stream.as_raw_fd()), "socket").ok()?;
            check(wolfSSH_SFTP_SetDefaultPath(ssh, HOME.as_ptr()), "files").ok()?;
            check(wolfSSH_SFTP_SetConfinePath(ssh, c"/".as_ptr()), "files").ok()?;
        }
        Some(channel)
    }

    fn status(&self, status: c_int) -> c_int {
        if status == WS_ErrorCodes_WS_FATAL_ERROR {
            unsafe { wolfSSH_get_error(self.ssh.as_ptr()) }
        } else {
            status
        }
    }

    fn accept(&self) -> c_int {
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        loop {
            let status = self.status(unsafe { wolfSSH_accept(self.ssh.as_ptr()) });
            if !retryable(status) || stopping() || Instant::now() >= deadline {
                return status;
            }
        }
    }

    fn run_command(&mut self) {
        let status = match unsafe { wolfSSH_GetSessionType(self.ssh.as_ptr()) } {
            WS_EXEC => self.exec(),
            WS_SHELL | WS_TERMINAL => terminal::run(self).unwrap_or(1),
            _ => return,
        };
        unsafe { wolfSSH_stream_exit(self.ssh.as_ptr(), status) };
    }

    fn exec(&mut self) -> c_int {
        let ssh = self.ssh.as_ptr();
        let line = unsafe { wolfSSH_GetSessionCommand(ssh) };
        let len = unsafe { wolfSSH_GetSessionCommandSz(ssh) } as usize;
        if !line.is_null() && (1..COMMAND_LIMIT).contains(&len) {
            // This wolfSSH getter returns len bytes followed by a NUL and
            // retains the command until the connection closes.
            let line = unsafe { std::slice::from_raw_parts(line.cast::<u8>(), len + 1) };
            if let Ok(command) = CStr::from_bytes_with_nul(line)
                && command
                    .to_bytes()
                    .iter()
                    .all(|byte| matches!(byte, b'\t' | b' '..=b'~'))
            {
                return Session::open().map_or(1, |mut shell| shell.run(command, self));
            }
        }
        let _ = self.write_all(b"Invalid command\n");
        2
    }

    fn sftp(&self) {
        let mut deadline = Instant::now() + IDLE_TIMEOUT;
        while !stopping() && Instant::now() < deadline {
            let status = self.status(unsafe { wolfSSH_SFTP_read(self.ssh.as_ptr()) });
            if matches!(
                status,
                WS_SUCCESS | WS_CHANNEL_DATA | WS_BAD_FILE | WS_PERMISSIONS
            ) {
                deadline = Instant::now() + IDLE_TIMEOUT;
            } else if !retryable(status) {
                break;
            }
        }
    }
}

impl terminal::Transport for Channel<'_> {
    fn stopping(&self) -> bool {
        stopping()
    }

    fn reset_budget(&mut self) {
        self.budget = OUTPUT_LIMIT;
    }
}

impl Drop for Channel<'_> {
    fn drop(&mut self) {
        unsafe { wolfSSH_free(self.ssh.as_ptr()) };
    }
}

impl Read for Channel<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let result = unsafe {
            wolfSSH_stream_read(self.ssh.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32)
        };
        if result >= 0 {
            Ok(result as usize)
        } else if retryable(self.status(result)) {
            Err(io::ErrorKind::WouldBlock.into())
        } else {
            Ok(0)
        }
    }
}

impl Write for Channel<'_> {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }
        if buffer.len() > self.budget {
            return Err(io::Error::other("SSH command output limit"));
        }
        let ssh = self.ssh.as_ptr();
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        while !stopping() && Instant::now() < deadline {
            // This wolfSSH API copies the bytes into its packet buffer.
            let sent = unsafe {
                wolfSSH_stream_send(ssh, buffer.as_ptr().cast_mut(), buffer.len() as u32)
            };
            if sent > 0 && sent as usize <= buffer.len() {
                self.budget -= sent as usize;
                return Ok(sent as usize);
            }
            if !retryable(self.status(sent)) {
                break;
            }
            let status = self.status(unsafe { wolfSSH_worker(ssh, ptr::null_mut()) });
            if status < 0 && status != WS_CHANNEL_DATA && !retryable(status) {
                break;
            }
        }
        Err(io::ErrorKind::BrokenPipe.into())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn mintley_wolf_random(buffer: *mut u8, size: u32) -> c_int {
    unsafe { sys::esp_fill_random(buffer.cast(), size as usize) };
    0
}

// The FAT volume has no POSIX ownership or descriptor-based mode changes.
fn unsupported() -> c_int {
    unsafe { *sys::__errno() = sys::ENOTSUP as c_int };
    -1
}

#[unsafe(no_mangle)]
extern "C" fn mintley_sftp_chown(_: *const c_char, _: wolf::uid_t, _: wolf::gid_t) -> c_int {
    unsupported()
}

#[unsafe(no_mangle)]
extern "C" fn mintley_sftp_fchown(_: c_int, _: wolf::uid_t, _: wolf::gid_t) -> c_int {
    unsupported()
}

#[unsafe(no_mangle)]
extern "C" fn mintley_sftp_fchmod(_: c_int, _: wolf::mode_t) -> c_int {
    unsupported()
}
