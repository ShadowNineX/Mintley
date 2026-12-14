//! Bounded app access below a host-selected shared-storage root.
use mintley_api::request::Status;
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::Path,
    sync::Mutex,
};

const MAX_FILE: usize = 256;
const MAX_FILES: usize = 16;
const MAX_TOTAL: u64 = 4096;
static LOCK: Mutex<()> = Mutex::new(());
const BACKUP: &str = ".mintley-old-";

// A narrow portable alphabet avoids path syntax, case aliases and Windows
// device names. The root is chosen by the trusted host, not by the guest.
fn segment(s: &str) -> bool {
    if s.is_empty()
        || s.len() > 32
        || !s
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
    {
        return false;
    }
    if !s.as_bytes()[0].is_ascii_alphanumeric() {
        return false;
    }
    !matches!(
        s,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

fn directory(path: &Path) -> Result<(), Status> {
    let meta = fs::symlink_metadata(path).map_err(|_| Status::Failed)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(Status::Denied);
    }
    Ok(())
}

// ESP-IDF FAT cannot rename over an existing file. Before publishing a new
// value, move the previous one aside. After a reset, the presence of the
// destination distinguishes a committed replacement from an interrupted one.
fn recover(folder: &Path) -> Result<(), Status> {
    let mut pending = None;
    for item in fs::read_dir(folder).map_err(|_| Status::Failed)? {
        let item = item.map_err(|_| Status::Failed)?;
        let name = item.file_name();
        let Some(old) = name.to_str().and_then(|s| s.strip_prefix(BACKUP)) else {
            continue;
        };
        let meta = fs::symlink_metadata(item.path()).map_err(|_| Status::Failed)?;
        if pending.is_some() || !segment(old) || !meta.is_file() || meta.len() > MAX_FILE as u64 {
            return Err(Status::Denied);
        }
        pending = Some((item.path(), folder.join(old)));
    }
    if let Some((backup, dest)) = pending {
        match fs::symlink_metadata(&dest) {
            Ok(meta) if meta.is_file() && meta.len() <= MAX_FILE as u64 => fs::remove_file(backup),
            Ok(_) => return Err(Status::Denied),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => fs::rename(backup, dest),
            Err(_) => return Err(Status::Failed),
        }
        .map_err(|_| Status::Failed)?;
    }
    Ok(())
}

fn publish(folder: &Path, temp: &Path, name: &str, replace: bool) -> std::io::Result<()> {
    let dest = folder.join(name);
    if !replace || !cfg!(target_os = "espidf") {
        return fs::rename(temp, dest);
    }
    let backup = folder.join(format!("{BACKUP}{name}"));
    fs::rename(&dest, &backup)?;
    if let Err(error) = fs::rename(temp, &dest) {
        let _ = fs::rename(&backup, &dest);
        return Err(error);
    }
    // A later operation can finish cleanup if the volume is interrupted.
    let _ = fs::remove_file(backup);
    Ok(())
}

/// The host must supply a trusted, dedicated root not concurrently modified by
/// other processes. Folder and file names are single lowercase ASCII segments.
pub fn execute(root: &Path, folder: &str, payload: &[u8]) -> Result<Vec<u8>, Status> {
    if !segment(folder) || payload.len() > 512 {
        return Err(Status::Invalid);
    }
    let _guard = LOCK.lock().map_err(|_| Status::Failed)?;
    directory(root)?;
    let folder_path = root.join(folder);
    let saving = payload.starts_with(b"save ");
    if saving {
        match fs::create_dir(&folder_path) {
            Ok(()) => (),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
            Err(_) => return Err(Status::Failed),
        }
    }
    directory(&folder_path)?;
    recover(&folder_path)?;
    let mut names = Vec::new();
    let mut total = 0u64;
    for entry in fs::read_dir(&folder_path).map_err(|_| Status::Failed)? {
        let entry = entry.map_err(|_| Status::Failed)?;
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| Status::Denied)?;
        let meta = fs::symlink_metadata(entry.path()).map_err(|_| Status::Failed)?;
        if name == ".mintley-tmp"
            && meta.file_type().is_file()
            && !meta.file_type().is_symlink()
            && meta.len() <= MAX_FILE as u64
        {
            continue;
        }
        if !segment(&name) || !meta.file_type().is_file() || meta.file_type().is_symlink() {
            return Err(Status::Denied);
        }
        if meta.len() > MAX_FILE as u64 {
            return Err(Status::Capacity);
        }
        total = total.checked_add(meta.len()).ok_or(Status::Capacity)?;
        names.push((name, meta.len()));
        if names.len() > MAX_FILES || total > MAX_TOTAL {
            return Err(Status::Capacity);
        }
    }
    if payload == b"list" {
        names.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let list = names
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes();
        return if list.len() <= MAX_FILE {
            Ok(list)
        } else {
            Err(Status::Capacity)
        };
    }
    if let Some(name) = payload.strip_prefix(b"read ") {
        let name = std::str::from_utf8(name).map_err(|_| Status::Invalid)?;
        if !segment(name) {
            return Err(Status::Invalid);
        }
        if !names.iter().any(|(n, _)| n == name) {
            return Err(Status::Failed);
        }
        let mut file = fs::File::open(folder_path.join(name)).map_err(|_| Status::Failed)?;
        let mut data = Vec::new();
        Read::by_ref(&mut file)
            .take((MAX_FILE + 1) as u64)
            .read_to_end(&mut data)
            .map_err(|_| Status::Failed)?;
        return if data.len() <= MAX_FILE {
            Ok(data)
        } else {
            Err(Status::Capacity)
        };
    }
    let rest = payload.strip_prefix(b"save ").ok_or(Status::Invalid)?;
    let split = rest
        .iter()
        .position(|&b| b == b'\n')
        .ok_or(Status::Invalid)?;
    let name = std::str::from_utf8(&rest[..split]).map_err(|_| Status::Invalid)?;
    if !segment(name) {
        return Err(Status::Invalid);
    }
    let data = &rest[split + 1..];
    if data.len() > MAX_FILE {
        return Err(Status::Capacity);
    }
    let old_len = names.iter().find(|(n, _)| n == name).map(|(_, n)| *n);
    if old_len.is_none() && names.len() >= MAX_FILES {
        return Err(Status::Capacity);
    }
    if total - old_len.unwrap_or(0) + data.len() as u64 > MAX_TOTAL {
        return Err(Status::Capacity);
    }
    // The temp name is intentionally outside the app-visible name alphabet.
    let temp = folder_path.join(".mintley-tmp");
    match fs::remove_file(&temp) {
        Ok(()) => (),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
        Err(_) => return Err(Status::Failed),
    }
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|_| Status::Failed)?;
    let result = file.write_all(data).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| publish(&folder_path, &temp, name, old_len.is_some()));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result.map_err(|_| Status::Failed)?;
    Ok(Vec::new())
}

#[cfg(test)]
#[path = "../../tests/services/shared.rs"]
mod tests;
