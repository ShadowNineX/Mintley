use super::{Handler, Session};
use crate::os::services::time;
use std::{
    ffi::CStr,
    io::Write,
    time::{SystemTime, UNIX_EPOCH},
};

pub(super) const USAGE: &str = "date [-u]";
pub(super) const HANDLER: Handler = Handler::Rust(run);

fn run(_: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    let utc = match args {
        [] => false,
        [arg] if *arg == c"-u" => true,
        _ => {
            let _ = writeln!(out, "Usage: {USAGE}");
            return 2;
        }
    };
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let Some(date) = time::date(ms, utc) else {
        let _ = writeln!(
            out,
            "Clock unset. Connect to Wi-Fi or set the time over USB."
        );
        return 1;
    };
    i32::from(writeln!(out, "{date}").is_err())
}
