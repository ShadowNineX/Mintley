//! Last usable Cloud slide. FAT cannot rename a file over an existing entry.
use mintley::apps::trmnl::Frame;
use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

const HEADER: usize = 9;
// The X uses 512-byte FAT sectors on wear-levelled flash. Repeated safe
// erases for a 305 KiB slide stalled USB for over a minute. Keep the whole
// record within 16 logical sectors, independent of the decoder's RAM limit.
const WRITE_BLOCK: usize = 512;
const LIMIT: usize = 16 * WRITE_BLOCK - HEADER;

// FAT holds its volume lock throughout one write. Bound each call and let
// the host give time to other tasks between writes, outside that lock.
// End the first block on a sector boundary despite the 9-byte file header.
fn write_image(file: &mut impl Write, image: &[u8], mut pause: impl FnMut()) -> io::Result<()> {
    let (first, rest) = image.split_at(image.len().min(WRITE_BLOCK - HEADER));
    file.write_all(first)?;
    for block in rest.chunks(WRITE_BLOCK) {
        pause();
        file.write_all(block)?;
    }
    Ok(())
}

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
pub fn save(
    path: &Path,
    deadline: u64,
    image: &[u8],
    changed: bool,
    pause: impl FnMut(),
) -> io::Result<()> {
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
    // If the previous publication stopped between unlink and rename,
    // preserve that recovery copy before opening another staging file.
    if !path.try_exists()? && pending.try_exists()? {
        fs::rename(&pending, path)?;
    }
    let mut file = File::create(&pending)?;
    let mut header = [1; HEADER];
    header[1..].copy_from_slice(&deadline.to_le_bytes());
    file.write_all(&header)?;
    write_image(&mut file, image, pause)?;
    file.sync_all()?;
    drop(file);
    remove(path)?;
    fs::rename(pending, path)
}

#[cfg(test)]
#[path = "../../../../tests/firmware/trmnl-cache.rs"]
mod tests;
