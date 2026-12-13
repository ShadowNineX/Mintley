//! Last usable Cloud slide. FAT cannot rename a file over an existing entry.
use super::Frame;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const LIMIT: usize = 400 * 1024;
const HEADER: usize = 9;

pub fn load(path: &Path) -> io::Result<(u64, Vec<u8>)> {
    let mut file = match File::open(path) {
        // Power may have been lost between unlinking and publishing a synced file.
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            File::open(path.with_extension("next"))?
        }
        result => result?,
    };
    let length = file.metadata()?.len();
    if !(HEADER as u64..=(LIMIT + HEADER) as u64).contains(&length) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut version = [0];
    let mut deadline = [0; 8];
    file.read_exact(&mut version)?;
    if version != [1] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    file.read_exact(&mut deadline)?;
    let len = length as usize - HEADER;
    let mut image = Vec::new();
    image.try_reserve_exact(len)?;
    image.resize(len, 0);
    file.read_exact(&mut image)?;
    Frame::decode(&image)?;
    Ok((u64::from_le_bytes(deadline), image))
}

fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

pub fn clear(path: &Path) -> io::Result<()> {
    remove(&path.with_extension("next"))?;
    remove(path)
}

/// The caller has already decoded and validated the complete image.
pub fn save(path: &Path, deadline: u64, image: &[u8], changed: bool) -> io::Result<()> {
    if image.len() > LIMIT {
        // Never revive an older slide after a newer, RAM-only slide.
        return clear(path);
    }
    // A hold or byte-identical download should not rewrite a whole slide.
    if !changed
        && let Ok(mut file) = File::options().write(true).open(path)
        && file.metadata()?.len() == (HEADER + image.len()) as u64
    {
        file.seek(SeekFrom::Start(1))?;
        file.write_all(&deadline.to_le_bytes())?;
        return file.sync_all();
    }
    let pending = path.with_extension("next");
    let mut file = File::create(&pending)?;
    file.write_all(&[1])?;
    file.write_all(&deadline.to_le_bytes())?;
    file.write_all(image)?;
    file.sync_all()?;
    drop(file);
    remove(path)?;
    fs::rename(pending, path)
}

#[cfg(test)]
#[path = "../../../tests/apps/trmnl/cache.rs"]
mod tests;
