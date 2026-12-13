use super::{Handler, Session};
use crate::os::services::reboot::{self, Mode};
use std::{ffi::CStr, io::Write};

pub(super) const USAGE: &str = "reboot [bootloader]";
pub(super) const HANDLER: Handler = Handler::Rust(run);

fn run(_: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    let (mode, message) = match args {
        [] => (Mode::Normal, "Restarting Mintley..."),
        [arg] if *arg == c"bootloader" => (
            Mode::Bootloader,
            "Restarting in USB flash mode. Keep USB connected.",
        ),
        _ => {
            let _ = writeln!(out, "Usage: {USAGE}");
            return 2;
        }
    };
    if let Err(reason) = reboot::request(mode) {
        let _ = writeln!(out, "reboot: {reason}");
        return 1;
    }
    i32::from(writeln!(out, "{message}").is_err())
}
