use super::{Handler, Session};
use crate::os::services::{
    radio::console::{self, Action, Password},
    ssh,
};
use mintley::os::wire::Radio::Wifi;
use std::{ffi::CStr, io::Write};

pub(super) const USAGE: &str =
    "wifi [status|on|off|scan|list|connect NUMBER_OR_SSID|disconnect|forget]";
pub(super) const HANDLER: Handler = Handler::Rust(run);

fn run(session: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    if args == [c"forget"] {
        return console::forget_wifi(out);
    }
    if let Some(result) = console::common(Wifi, args, out) {
        return result;
    }
    let [op, target] = args else {
        let _ = writeln!(out, "Usage: {USAGE}");
        return 2;
    };
    if *op != c"connect" {
        let _ = writeln!(out, "Usage: {USAGE}");
        return 2;
    }
    if ssh::active() {
        let _ = writeln!(out, "Stop SSH and use USB to change the Wi-Fi connection.");
        return 1;
    }
    let Ok(value) = target.to_str() else { return 2 };
    let ssid = if let Some(item) = console::lookup(Wifi, value) {
        let Some(ssid) = console::ssid(&item) else {
            return 1;
        };
        if !item.protected {
            return console::submit(Wifi, Action::Join(ssid, Password(Vec::new())), out);
        }
        ssid
    } else if (1..=32).contains(&value.len()) && !value.bytes().all(|b| b.is_ascii_digit()) {
        value.as_bytes().to_vec()
    } else {
        let _ = writeln!(out, "Choose a network from wifi scan.");
        return 1;
    };
    if !session.interactive {
        let _ = writeln!(out, "Use an interactive terminal for password entry.");
        return 1;
    }
    session.password_for.replace(Some(ssid));
    0
}
