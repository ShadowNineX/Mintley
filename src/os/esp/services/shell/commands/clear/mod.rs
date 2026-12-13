use super::{Handler, Session};
use std::{ffi::CStr, io::Write};

pub(super) const USAGE: &str = "clear [-x]";
pub(super) const HANDLER: Handler = Handler::Rust(run);
pub(in crate::os) const CLEAR_SCREEN: &[u8] = b"\x1b[H\x1b[2J";

fn run(_: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    let sequence: &[u8] = match args {
        [] => b"\x1b[H\x1b[2J\x1b[3J",
        [option] if *option == c"-x" => CLEAR_SCREEN,
        _ => {
            let _ = writeln!(out, "Usage: {USAGE}");
            return 2;
        }
    };
    i32::from(out.write_all(sequence).is_err())
}
