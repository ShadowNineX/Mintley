//! Sign a Mintley package. The private seed is read only from the environment.
use mintley_services::{apps::UserAppId, package};
use std::{env, fs, io::Write, process::ExitCode};

fn run() -> Result<(), &'static str> {
    let mut args: Vec<_> = env::args().skip(1).collect();
    let unsigned = args.first().is_some_and(|arg| arg == "--unsigned");
    if unsigned {
        args.remove(0);
    }
    if args.len() != 6 {
        return Err(
            "usage: mintley-sign [--unsigned] <id> <version> <permissions-mask> <services-mask> <input.wasm> <output.pkg>",
        );
    }
    let id = UserAppId::parse(&args[0]).ok_or("invalid app ID")?;
    let version = args[1].parse().map_err(|_| "invalid version")?;
    let permissions = args[2].parse().map_err(|_| "invalid permissions mask")?;
    let services = args[3].parse().map_err(|_| "invalid services mask")?;
    let image = fs::read(&args[4]).map_err(|_| "cannot read input")?;
    let result = if unsigned {
        package::develop(id, version, permissions, services, &image)
            .map_err(|_| "invalid package")?
    } else {
        let secret =
            env::var("MINTLEY_SIGNING_SEED").map_err(|_| "MINTLEY_SIGNING_SEED is required")?;
        let bytes = secret.as_bytes();
        if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
            return Err("invalid signing seed");
        }
        let mut seed = [0u8; 32];
        for (out, pair) in seed.iter_mut().zip(bytes.as_chunks::<2>().0.iter()) {
            *out = u8::from_str_radix(
                std::str::from_utf8(pair).map_err(|_| "invalid signing seed")?,
                16,
            )
            .map_err(|_| "invalid signing seed")?;
        }
        package::sign(id, version, permissions, services, &image, &seed)
            .map_err(|_| "invalid package")?
    };
    let mut output = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&args[5])
        .map_err(|_| "cannot create output (it may already exist)")?;
    output
        .write_all(&result)
        .map_err(|_| "cannot write output")?;
    Ok(())
}
fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
