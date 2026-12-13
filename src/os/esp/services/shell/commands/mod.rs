//! BreezyBox calls this port after trying its own built-ins. One registry drives
//! command lookup, /bin provisioning and help for both shell transports.
use super::Session;
use esp_idf_sys as sys;
use std::{
    ffi::{CStr, c_char, c_int},
    io::Write,
    ptr,
};

pub(in crate::os) use apps::{enable_local_http, take_apps_changed};
pub(in crate::os) use clear::CLEAR_SCREEN;

enum Handler {
    Builtin,
    Upstream(unsafe extern "C" fn(c_int, *mut *mut c_char) -> c_int),
    Rust(fn(&Session, &[&CStr], &mut dyn Write) -> c_int),
}

struct Command {
    name: &'static str,
    usage: &'static str,
    handler: Handler,
}

macro_rules! commands {
    ($($name:ident),+ $(,)?) => {
        $(mod $name;)+
        static COMMANDS: &[Command] = &[$(Command {
            name: stringify!($name), usage: $name::USAGE, handler: $name::HANDLER,
        }),+];
    };
}

commands!(
    apps, bluetooth, cat, cd, clear, cp, echo, head, help, ls, mkdir, mv, printf, pwd, reboot, rm,
    tail, wc, wifi
);

pub(in crate::os) fn names() -> impl Iterator<Item = &'static str> {
    COMMANDS.iter().map(|command| command.name)
}

/// All arguments are valid only until the calling BreezyBox invocation returns.
pub(super) unsafe fn dispatch(
    session: *mut Session,
    entries: &[*mut c_char],
    output: &mut dyn Write,
) -> Option<c_int> {
    let raw = unsafe { CStr::from_ptr(entries[0]) }.to_bytes();
    let name = raw.strip_prefix(b"/bin/").unwrap_or(raw);
    let Some(command) = COMMANDS.iter().find(|c| c.name.as_bytes() == name) else {
        return apps::launch(unsafe { &*session }, raw, entries.len(), output);
    };
    let argc = entries.len() as c_int;
    match command.handler {
        Handler::Rust(run) => {
            let mut args = Vec::new();
            if args.try_reserve_exact(entries.len() - 1).is_err() {
                return Some(1);
            }
            args.extend(entries[1..].iter().map(|p| unsafe { CStr::from_ptr(*p) }));
            Some(run(unsafe { &*session }, &args, output))
        }
        Handler::Builtin | Handler::Upstream(_) => {
            // The upstream shell has already handled bare cd, echo and pwd.
            // Normalize absolute /bin paths and preserve the argv terminator.
            let mut argv = entries.to_vec();
            argv[0] = unsafe { argv[0].add(raw.len() - name.len()) };
            argv.push(ptr::null_mut());
            if let Handler::Upstream(run) = command.handler {
                return Some(unsafe { run(argc, argv.as_mut_ptr()) });
            }
            let mut status = 0;
            let handled = unsafe {
                sys::sh_run_builtin(
                    (*session).state.as_mut_ptr(),
                    argc,
                    argv.as_mut_ptr(),
                    &mut status,
                )
            };
            (handled != 0).then_some(status)
        }
    }
}
