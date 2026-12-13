use super::{Handler, Session};
use crate::os::services::radio::console::{self, Action};
use mintley::os::wire::Radio::Ble;
use std::{ffi::CStr, io::Write};

pub(super) const USAGE: &str = "bluetooth [status|on|off|scan|list|connect NUMBER|disconnect]";
pub(super) const HANDLER: Handler = Handler::Rust(run);

fn run(_: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    if let Some(result) = console::common(Ble, args, out) {
        return result;
    }
    if let [op, target] = args
        && *op == c"connect"
    {
        let Some(item) = target.to_str().ok().and_then(|s| console::lookup(Ble, s)) else {
            let _ = writeln!(out, "Choose a device from bluetooth scan.");
            return 1;
        };
        if !item.connectable {
            let _ = writeln!(out, "Device is advertising only.");
            return 1;
        }
        return console::submit(Ble, Action::Bluetooth(item.id), out);
    }
    let _ = writeln!(out, "Usage: {USAGE}");
    2
}
