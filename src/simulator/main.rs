mod desktop;
mod emulator;
mod enrollment;
#[cfg(test)]
#[path = "../../tests/simulator/guest.rs"]
mod guest_test;
mod keyboard;
mod peripherals;
mod provisioning;
mod store;
mod target;
mod touchbar;
#[cfg(windows)]
mod windows;

use std::{error::Error, ffi::OsString, fs::File, io::Read, path::PathBuf};

use mintley::os::apps::UserAppId;
use mintley::os::package::MAX_PACKAGE_BYTES;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_deref().is_none_or(|arg| arg == "--esp") {
        let mut installs = Vec::new();
        let mut emulator_args = Vec::new();
        while let Some(arg) = args.next() {
            if arg == "--" {
                emulator_args.push(arg);
                emulator_args.extend(args);
                break;
            }
            if arg != "--install-app" {
                emulator_args.push(arg);
                continue;
            }
            let path = args.next().ok_or("--install-app requires ID=FILE.wasm")?;
            let (id, path) = path
                .to_str()
                .and_then(|spec| spec.split_once('='))
                .and_then(|(id, file)| Some((UserAppId::parse(id)?, PathBuf::from(file))))
                .ok_or("--install-app requires a valid app ID and file (ID=FILE.wasm)")?;
            let mut image = Vec::new();
            File::open(path)?
                .take((MAX_PACKAGE_BYTES + 1) as u64)
                .read_to_end(&mut image)?;
            if image.is_empty() || image.len() > MAX_PACKAGE_BYTES {
                return Err(format!("App must be between 1 and {MAX_PACKAGE_BYTES} bytes").into());
            }
            installs.push((id, image));
        }
        let provisioning = if emulator_args.iter().any(|arg| arg == "--trmnl-demo") {
            Vec::new()
        } else {
            provisioning::boot_commands()
        };
        let (program, args) = emulator_command(emulator_args);
        return desktop::run(target::Target::Esp(emulator::Emulator::spawn(
            std::process::Command::new(program).args(args),
            installs,
            provisioning,
        )?));
    }
    let path = if first.as_deref().is_some_and(|arg| arg == "--native") {
        args.next().unwrap_or_else(|| ".mintley/focus.state".into())
    } else {
        first.unwrap()
    };
    if args.next().is_some() {
        return Err("Usage: mintley --native [state-file]".into());
    }
    desktop::run(target::Target::Native(mintley::os::runtime::Device::boot(
        store::Store::open(PathBuf::from(path))?,
    )?))
}

fn emulator_command(args: Vec<OsString>) -> (OsString, Vec<OsString>) {
    let mut args = args.into_iter().peekable();
    if args
        .peek()
        .is_some_and(|arg| !arg.to_string_lossy().starts_with('-'))
    {
        return (args.next().unwrap(), args.collect());
    }
    let mut command_args = Vec::new();
    let program = if cfg!(windows) {
        command_args.extend(["--exec".into(), "env".into()]);
        #[cfg(windows)]
        if let Some(offset) = windows::utc_offset_minutes() {
            command_args.push(format!("MINTLEY_UTC_OFFSET_MINUTES={offset}").into());
        }
        if let Some(percent) = std::env::var("MINTLEY_SIM_BATTERY")
            .ok()
            .and_then(|value| value.parse::<u8>().ok())
            .filter(|&value| value <= 100)
        {
            command_args.push(format!("MINTLEY_SIM_BATTERY={percent}").into());
        }
        if let Some(millivolts) = std::env::var("MINTLEY_SIM_BATTERY_MV")
            .ok()
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|&value| (2_000..=5_000).contains(&value))
        {
            command_args.push(format!("MINTLEY_SIM_BATTERY_MV={millivolts}").into());
        }
        command_args.push("bash".into());
        "wsl"
    } else {
        "bash"
    };
    command_args.push("firmware/run.sh".into());
    command_args.extend(args);
    (program.into(), command_args)
}
