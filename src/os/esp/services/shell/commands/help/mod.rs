use super::{COMMANDS, Handler, Session, names};
use std::{ffi::CStr, io::Write};

pub(super) const USAGE: &str = "help [COMMAND]";
pub(super) const HANDLER: Handler = Handler::Rust(run);

fn run(_: &Session, args: &[&CStr], out: &mut dyn Write) -> i32 {
    match args {
        [] => {
            for (index, name) in names().enumerate() {
                if index > 0 && out.write_all(b" ").is_err()
                    || out.write_all(name.as_bytes()).is_err()
                {
                    return 1;
                }
            }
            i32::from(out.write_all(b" passwd\n").is_err())
        }
        [name] => {
            if name.to_bytes() == b"passwd" {
                return i32::from(
                    out.write_all(b"passwd (interactive terminal only)\n")
                        .is_err(),
                );
            }
            if let Some(command) = COMMANDS
                .iter()
                .find(|c| c.name.as_bytes() == name.to_bytes())
            {
                return i32::from(writeln!(out, "{}", command.usage).is_err());
            }
            let _ = writeln!(out, "help: unknown command");
            1
        }
        _ => {
            let _ = writeln!(out, "Usage: {USAGE}");
            2
        }
    }
}
