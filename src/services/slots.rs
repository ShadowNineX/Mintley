//! Two-slot committed record storage. The caller serializes access.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::PathBuf,
};
const RECORD_BYTES: usize = 16;
const COMMIT_BYTES: usize = 16;
const HEADER_BYTES: usize = RECORD_BYTES + COMMIT_BYTES;
const COMMIT_MAGIC: &[u8; 8] = b"MINTAPP1";

#[derive(Debug)]
struct Corrupt(&'static str);

impl std::fmt::Display for Corrupt {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(self.0)
    }
}
impl std::error::Error for Corrupt {}

/// Distinguish verified integrity failures from unrelated filesystem errors.
pub fn corrupt(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, Corrupt(message))
}

pub fn is_corrupt(error: &io::Error) -> bool {
    error.get_ref().is_some_and(|source| source.is::<Corrupt>())
}

pub struct Records {
    pub slots: [PathBuf; 2],
    pub max_bytes: usize,
    pub crc32: fn(&[u8]) -> u32,
}
pub struct Record {
    pub slot: usize,
    generation: u64,
    len: usize,
    checksum: u32,
}
struct Candidate {
    record: Record,
    file: File,
}
impl Records {
    fn removal_marker(&self) -> io::Result<PathBuf> {
        self.slots[0]
            .parent()
            .map(|dir| dir.join(".removing"))
            .ok_or_else(|| io::Error::other("slot directory missing"))
    }

    /// Once present, this marker hides all slots until explicit removal finishes.
    pub fn removal_pending(&self) -> io::Result<bool> {
        match fs::symlink_metadata(self.removal_marker()?) {
            Ok(_) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn begin_removal(&self) -> io::Result<()> {
        self.prepare()?;
        let file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.removal_marker()?)?;
        file.sync_all()
    }

    /// Call only after both slots and the public launcher have been removed.
    pub fn finish_removal(&self) -> io::Result<()> {
        for slot in &self.slots {
            match fs::symlink_metadata(slot) {
                Ok(_) => return Err(io::Error::other("removal still has package slots")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        match fs::remove_file(self.removal_marker()?) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub fn prepare(&self) -> io::Result<()> {
        for slot in &self.slots {
            fs::create_dir_all(slot.parent().unwrap())?;
        }
        Ok(())
    }
    pub fn latest(&self) -> io::Result<Option<(Record, Vec<u8>)>> {
        if self.removal_pending()? {
            return Ok(None);
        }
        self.latest_for_removal()
    }

    /// Inspect hidden slots only while completing an explicit uninstall.
    pub fn latest_for_removal(&self) -> io::Result<Option<(Record, Vec<u8>)>> {
        let mut records = [self.candidate(0)?, self.candidate(1)?];
        if records[0].as_ref().map(|entry| entry.record.generation)
            < records[1].as_ref().map(|entry| entry.record.generation)
        {
            records.swap(0, 1);
        }
        if let Some(Candidate { record, mut file }) = records.into_iter().flatten().next() {
            let mut image = vec![0; record.len];
            match file.read_exact(&mut image) {
                Ok(()) if (self.crc32)(&image) == record.checksum => {
                    return Ok(Some((record, image)));
                }
                Ok(()) => {
                    return Err(corrupt("committed slot checksum mismatch"));
                }
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                    return Err(corrupt("committed slot truncated"));
                }
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }

    fn candidate(&self, slot: usize) -> io::Result<Option<Candidate>> {
        let mut file = match File::open(&self.slots[slot]) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut header = [0; HEADER_BYTES];
        let mut count = 0;
        while count < HEADER_BYTES {
            let n = file.read(&mut header[count..])?;
            if n == 0 {
                break;
            }
            count += n;
        }
        if count < HEADER_BYTES {
            if count > RECORD_BYTES && header[RECORD_BYTES..count].iter().any(|&b| b != 0) {
                return Err(corrupt("partial commit marker"));
            }
            return Ok(None);
        }
        let (fields, commit) = header.split_at(RECORD_BYTES);
        if commit.iter().all(|&b| b == 0) {
            return Ok(None);
        }
        let fields_crc = u32::from_le_bytes(commit[8..12].try_into().unwrap());
        if &commit[..8] != COMMIT_MAGIC
            || commit[12..] != [0; 4]
            || (self.crc32)(fields) != fields_crc
        {
            return Err(corrupt("corrupt commit marker"));
        }
        let generation = u64::from_le_bytes(fields[..8].try_into().unwrap());
        let len = u32::from_le_bytes(fields[8..12].try_into().unwrap()) as usize;
        if generation == 0 || !(1..=self.max_bytes).contains(&len) {
            return Err(corrupt("invalid committed slot header"));
        }
        Ok(Some(Candidate {
            record: Record {
                slot,
                generation,
                len,
                checksum: u32::from_le_bytes(fields[12..16].try_into().unwrap()),
            },
            file,
        }))
    }

    pub fn commit(&self, previous: Option<Record>, image: &[u8]) -> io::Result<()> {
        self.commit_with(previous, image, |_| Ok(()))
    }

    fn commit_with(
        &self,
        previous: Option<Record>,
        image: &[u8],
        mut checkpoint: impl FnMut(u8) -> io::Result<()>,
    ) -> io::Result<()> {
        if image.is_empty() || image.len() > self.max_bytes || image.len() > u32::MAX as usize {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let (slot, generation) = match previous {
            Some(record) => (
                1 - record.slot,
                record
                    .generation
                    .checked_add(1)
                    .ok_or_else(|| io::Error::other("apps generation exhausted"))?,
            ),
            None => (0, 1),
        };
        let mut fields = [0; RECORD_BYTES];
        fields[..8].copy_from_slice(&generation.to_le_bytes());
        fields[8..12].copy_from_slice(&(image.len() as u32).to_le_bytes());
        fields[12..16].copy_from_slice(&(self.crc32)(image).to_le_bytes());
        let mut commit = [0; COMMIT_BYTES];
        commit[..8].copy_from_slice(COMMIT_MAGIC);
        commit[8..12].copy_from_slice(&(self.crc32)(&fields).to_le_bytes());

        // Keep the other file intact. Invalidate this slot before reusing its data blocks.
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&self.slots[slot])?;
        checkpoint(0)?;
        file.write_all(&[0; HEADER_BYTES])?;
        file.sync_all()?;
        checkpoint(1)?;
        file.rewind()?;
        file.write_all(&fields)?;
        file.seek(SeekFrom::Start(HEADER_BYTES as u64))?;
        file.write_all(image)?;
        file.sync_all()?;
        checkpoint(2)?;
        file.seek(SeekFrom::Start(RECORD_BYTES as u64))?;
        file.write_all(&commit)?;
        file.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temp::TestDir;
    use crate::{apps::UserAppId, package};
    fn crc(bytes: &[u8]) -> u32 {
        let mut crc = flate2::Crc::new();
        crc.update(bytes);
        crc.sum()
    }
    fn records() -> (TestDir, Records) {
        let dir = TestDir::new();
        let slots = [dir.join("a"), dir.join("b")];
        let records = Records {
            slots,
            max_bytes: package::MAX_PACKAGE_BYTES,
            crc32: crc,
        };
        records.prepare().unwrap();
        (dir, records)
    }
    #[test]
    fn interrupted_signed_update_preserves_previous_committed_slot() {
        let id = UserAppId::parse("clock-test").unwrap();
        let old = package::sign(id, 1, 1, 2, b"\0asm\x01\0\0\0", &[42; 32]).unwrap();
        let new = package::sign(id, 2, 1, 2, b"\0asm\x01\0\0\0", &[42; 32]).unwrap();
        assert!(package::check_update(id, &old, &new).unwrap());
        for stage in 0..3 {
            let (_dir, records) = records();
            records.commit(None, &old).unwrap();
            let previous = records.latest().unwrap().unwrap().0;
            assert!(
                records
                    .commit_with(Some(previous), &new, |s| if s == stage {
                        Err(io::Error::other("interrupted"))
                    } else {
                        Ok(())
                    })
                    .is_err()
            );
            let recovered = records.latest().unwrap().unwrap().1;
            assert_eq!(recovered, old);
            assert_eq!(package::verify(&recovered).unwrap().unwrap().version, 1);
        }
        let (_dir, records) = records();
        records.commit(None, &old).unwrap();
        let previous = records.latest().unwrap().unwrap().0;
        records.commit(Some(previous), &new).unwrap();
        assert_eq!(
            package::verify(&records.latest().unwrap().unwrap().1)
                .unwrap()
                .unwrap()
                .version,
            2
        );
        let mut file = OpenOptions::new()
            .write(true)
            .open(&records.slots[1])
            .unwrap();
        file.seek(SeekFrom::Start(HEADER_BYTES as u64)).unwrap();
        file.write_all(b"X").unwrap();
        drop(file);
        assert!(
            matches!(records.latest(), Err(error) if error.kind() == io::ErrorKind::InvalidData)
        );
    }
    #[test]
    fn damaged_commit_metadata_fails_closed() {
        for offset in [0u64, 8, 16, 24] {
            let (_dir, records) = records();
            records.commit(None, b"old").unwrap();
            let previous = records.latest().unwrap().unwrap().0;
            records.commit(Some(previous), b"new").unwrap();
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .open(&records.slots[1])
                .unwrap();
            file.seek(SeekFrom::Start(offset)).unwrap();
            let mut byte = [0];
            file.read_exact(&mut byte).unwrap();
            file.seek(SeekFrom::Start(offset)).unwrap();
            file.write_all(&[byte[0] ^ 1]).unwrap();
            drop(file);
            assert!(
                matches!(records.latest(), Err(error) if error.kind() == io::ErrorKind::InvalidData),
                "offset {offset}"
            );
        }
        let (_dir, records) = records();
        records.commit(None, b"old").unwrap();
        let previous = records.latest().unwrap().unwrap().0;
        records.commit(Some(previous), b"new").unwrap();
        OpenOptions::new()
            .write(true)
            .open(&records.slots[1])
            .unwrap()
            .set_len((HEADER_BYTES - 1) as u64)
            .unwrap();
        assert!(
            matches!(records.latest(), Err(error) if error.kind() == io::ErrorKind::InvalidData)
        );
    }

    #[test]
    fn interrupted_uninstall_hides_every_slot_until_explicit_completion() {
        let (_dir, records) = records();
        records.commit(None, b"old").unwrap();
        let previous = records.latest().unwrap().unwrap().0;
        records.commit(Some(previous), b"new").unwrap();
        records.begin_removal().unwrap();
        assert!(records.removal_pending().unwrap());
        assert!(records.latest().unwrap().is_none());
        assert!(records.finish_removal().is_err());
        fs::remove_file(&records.slots[1]).unwrap();
        assert!(records.latest().unwrap().is_none());
        assert!(records.finish_removal().is_err());
        assert_eq!(records.latest_for_removal().unwrap().unwrap().1, b"old");
        fs::remove_file(&records.slots[0]).unwrap();
        records.finish_removal().unwrap();
        assert!(!records.removal_pending().unwrap());
        assert!(records.latest().unwrap().is_none());
    }

    #[test]
    fn corruption_is_distinct_from_unrelated_invalid_data_errors() {
        let (_damaged_dir, damaged) = records();
        damaged.commit(None, b"good").unwrap();
        let mut file = OpenOptions::new()
            .write(true)
            .open(&damaged.slots[0])
            .unwrap();
        file.seek(SeekFrom::Start(HEADER_BYTES as u64)).unwrap();
        file.write_all(b"X").unwrap();
        drop(file);
        let error = match damaged.latest() {
            Err(error) => error,
            _ => panic!("expected corruption"),
        };
        assert!(is_corrupt(&error));
        assert!(!is_corrupt(&io::Error::from(io::ErrorKind::InvalidData)));
        assert!(!is_corrupt(&io::Error::from(
            io::ErrorKind::PermissionDenied
        )));
        let (_other_dir, other) = records();
        other.commit(None, b"other").unwrap();
        assert_eq!(other.latest().unwrap().unwrap().1, b"other");
    }
}
