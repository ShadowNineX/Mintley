//! Public Unix namespace shared by the shell and SFTP. Private app records,
//! device keys and the wear-leveling mount are outside this root.
use std::{
    ffi::CStr,
    fs, io,
    path::{Path, PathBuf},
};

pub const ROOT: &str = "/data/root";
pub const HOME: &CStr = c"/home";
pub const SEARCH_PATH: &CStr = c"/bin:/usr/bin";
pub const MAX_PATH: usize = 255 - ROOT.len();

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum PathError {
    Empty,
    Invalid,
    TooLong,
}

/// Resolve relative names before adding the private mount prefix. FAT treats
/// backslashes, drive letters and trailing spaces differently from Unix.
pub fn resolve(cwd: &str, name: &str) -> Result<String, PathError> {
    if name.is_empty() {
        return Err(PathError::Empty);
    }
    let mut result = String::new();
    let base = if name.starts_with('/') { "" } else { cwd };
    for part in base.split('/').chain(name.split('/')) {
        match part {
            "" | "." => {}
            ".." => result.truncate(result.rfind('/').unwrap_or(0)),
            _ => {
                if part.contains(['\\', ':', '\0'])
                    || part.ends_with([' ', '.'])
                    || part.chars().any(char::is_control)
                {
                    return Err(PathError::Invalid);
                }
                if result.len() + 1 + part.len() > MAX_PATH {
                    return Err(PathError::TooLong);
                }
                result.push('/');
                result.push_str(part);
            }
        }
    }
    if result.is_empty() {
        result.push('/');
    }
    Ok(result)
}

/// Translate an absolute Mintley path at the ESP-IDF filesystem boundary.
/// Even a parent reference from the root stays inside the public namespace.
pub fn path(name: &str) -> io::Result<PathBuf> {
    if !name.starts_with('/') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "expected absolute path",
        ));
    }
    let name = resolve("/", name)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "invalid Mintley path"))?;
    Ok(Path::new(ROOT).join(&name[1..]))
}

/// Only canonical, user-facing paths can be writable. Managed directories and
/// generated launchers are changed by the package manager alone.
pub fn writable(path: &str) -> bool {
    let Some((directory, tail)) = path.strip_prefix('/').and_then(|path| path.split_once('/'))
    else {
        return false;
    };
    !tail.is_empty()
        && matches!(directory, "home" | "tmp" | "var" | "etc")
        && !path.eq_ignore_ascii_case("/etc/os-release")
}

pub fn provision<'a>(root: &Path, commands: impl IntoIterator<Item = &'a str>) -> io::Result<()> {
    for directory in [
        "bin",
        "usr/bin",
        "etc",
        "home/trmnl",
        "var/lib/trmnl",
        "tmp",
    ] {
        fs::create_dir_all(root.join(directory))?;
    }
    for name in commands {
        ensure(
            &root.join("bin").join(name),
            &format!("Mintley built-in command: {name}\n"),
        )?;
    }
    ensure(
        &root.join("etc/os-release"),
        concat!(
            "NAME=Mintley\nID=mintley\nVERSION_ID=",
            env!("CARGO_PKG_VERSION"),
            "\n"
        ),
    )?;
    let keyboard = root.join("etc/keyboard");
    if !keyboard.try_exists()? {
        fs::write(keyboard, b"us\n")?;
    }
    Ok(())
}

pub fn ensure(path: &Path, contents: &str) -> io::Result<()> {
    if fs::metadata(path).is_ok_and(|info| info.len() == contents.len() as u64)
        && fs::read(path).is_ok_and(|current| current == contents.as_bytes())
    {
        return Ok(());
    }
    fs::write(path, contents)
}

#[cfg(test)]
#[path = "../../tests/os/filesystem.rs"]
mod tests;
