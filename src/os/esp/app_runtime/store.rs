use std::{
    error::Error,
    fs::{self, File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use crate::os::storage::{self, crc32};
use mintley::os::apps::{Failure, MAX_MODULE_BYTES, UserAppId};
use mintley::os::{filesystem, package};

const MAX_APP_BYTES: usize = MAX_MODULE_BYTES;
const RECORD_BYTES: usize = 16;
const COMMIT_BYTES: usize = 16;
const HEADER_BYTES: usize = RECORD_BYTES + COMMIT_BYTES;
const COMMIT_MAGIC: &[u8; 8] = b"MINTAPP1";

// Serialize package transactions across all AppStore handles.
fn lock_packages() -> io::Result<MutexGuard<'static, ()>> {
    static PACKAGES: Mutex<()> = Mutex::new(());
    PACKAGES
        .lock()
        .map_err(|_| io::Error::other("package lock poisoned"))
}

pub struct AppStore {
    apps: PathBuf,
}

struct Records {
    slots: [PathBuf; 2],
}

struct Record {
    slot: usize,
    generation: u64,
    len: usize,
    checksum: u32,
}

struct Candidate {
    record: Record,
    file: File,
}

impl AppStore {
    pub fn open() -> Result<Self, Box<dyn Error>> {
        let apps = storage::mount_data()?.join("apps");
        fs::create_dir_all(apps.join("packages"))?;
        Ok(Self { apps })
    }

    pub fn load(&self, id: UserAppId) -> io::Result<Option<Vec<u8>>> {
        let _lock = lock_packages()?;
        self.records(id).image()
    }

    pub fn catalog(&self) -> io::Result<Vec<UserAppId>> {
        let _lock = lock_packages()?;
        self.installed_ids()
    }

    fn installed_ids(&self) -> io::Result<Vec<UserAppId>> {
        let mut ids = Vec::new();
        for directory in fs::read_dir(self.apps.join("packages"))? {
            let directory = directory?;
            if !directory.file_type()?.is_dir() {
                continue;
            }
            if let Some(id) = directory.file_name().to_str().and_then(UserAppId::parse)
                && self.records(id).has_image()?
            {
                ids.push(id);
            }
        }
        ids.sort_unstable();
        Ok(ids)
    }

    /// Restore the public directory after a reset between updating a package
    /// and creating or removing its launcher. Committed slots are authoritative.
    pub(super) fn sync_launchers(&self) -> io::Result<()> {
        let _lock = lock_packages()?;
        let ids = self.installed_ids()?;
        for entry in fs::read_dir(Path::new(filesystem::ROOT).join("usr/bin"))? {
            let entry = entry?;
            if let Some(id) = entry.file_name().to_str().and_then(UserAppId::parse)
                && ids.binary_search(&id).is_err()
            {
                fs::remove_file(entry.path())?;
            }
        }
        ids.into_iter().try_for_each(create_launcher)
    }

    pub fn install(&self, id: UserAppId, image: &[u8]) -> Result<(), Failure> {
        let decoded = package::decode(image)?;
        super::wasm::validate(&decoded)?;
        let packed = package::pack(&decoded)?;
        let image = packed.as_ref();
        let _lock = lock_packages().map_err(|_| Failure::Storage)?;
        let records = self.records(id);
        let previous = records
            .latest()
            .map_err(|_| Failure::Storage)?
            .map(|(record, _)| record);
        let new_app = previous.is_none();
        let result = create_launcher(id)
            .and_then(|_| records.prepare())
            .and_then(|()| records.commit(previous, image));
        if result.is_err() && new_app {
            let _ = fs::remove_file(launcher(id));
            for slot in &records.slots {
                let _ = fs::remove_file(slot);
            }
            let _ = fs::remove_dir(records.slots[0].parent().unwrap());
        }
        result.map_err(|error| {
            if error.kind() == io::ErrorKind::StorageFull {
                Failure::StorageFull
            } else {
                Failure::Storage
            }
        })
    }

    pub fn remove(&self, id: UserAppId) -> io::Result<()> {
        let _lock = lock_packages()?;
        let records = self.records(id);
        let active = records.latest()?.map_or(1, |(record, _)| record.slot);
        // Remove the backup first so a restart cannot restore it after removal.
        // Unlinking also works when the volume has no space for a new file.
        for slot in [1 - active, active] {
            match fs::remove_file(&records.slots[slot]) {
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        let _ = fs::remove_dir(records.slots[0].parent().unwrap());
        match fs::remove_file(launcher(id)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        Ok(())
    }

    fn records(&self, id: UserAppId) -> Records {
        let dir = self.apps.join("packages").join(id.as_str());
        let slots = ["slot-a.bin", "slot-b.bin"].map(|slot| dir.join(slot));
        Records { slots }
    }
}

impl Records {
    fn prepare(&self) -> io::Result<()> {
        for slot in &self.slots {
            fs::create_dir_all(slot.parent().unwrap())?;
        }
        Ok(())
    }

    fn image(&self) -> io::Result<Option<Vec<u8>>> {
        let Some((_, image)) = self.latest()? else {
            return Ok(None);
        };
        match package::decode(&image).map_err(|_| io::ErrorKind::InvalidData)? {
            std::borrow::Cow::Borrowed(_) => Ok(Some(image)),
            std::borrow::Cow::Owned(decoded) => Ok(Some(decoded)),
        }
    }

    fn has_image(&self) -> io::Result<bool> {
        // Listing or replacing apps needs only the validated record, never an inflater.
        Ok(self.latest()?.is_some())
    }

    fn latest(&self) -> io::Result<Option<(Record, Vec<u8>)>> {
        let mut records = [self.candidate(0)?, self.candidate(1)?];
        if records[0].as_ref().map(|entry| entry.record.generation)
            < records[1].as_ref().map(|entry| entry.record.generation)
        {
            records.swap(0, 1);
        }
        for Candidate { record, mut file } in records.into_iter().flatten() {
            let mut image = vec![0; record.len];
            match file.read_exact(&mut image) {
                Ok(()) if crc32(&image) == record.checksum => {
                    return Ok(Some((record, image)));
                }
                Ok(()) => (),
                Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => (),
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
        match file.read_exact(&mut header) {
            Ok(()) => (),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error),
        }
        let (fields, commit) = header.split_at(RECORD_BYTES);
        let fields_crc = u32::from_le_bytes(commit[8..12].try_into().unwrap());
        if &commit[..8] != COMMIT_MAGIC || commit[12..] != [0; 4] || crc32(fields) != fields_crc {
            return Ok(None);
        }
        let generation = u64::from_le_bytes(fields[..8].try_into().unwrap());
        let len = u32::from_le_bytes(fields[8..12].try_into().unwrap()) as usize;
        if generation == 0 || !(1..=MAX_APP_BYTES).contains(&len) {
            return Ok(None);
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

    fn commit(&self, previous: Option<Record>, image: &[u8]) -> io::Result<()> {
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
        fields[12..16].copy_from_slice(&crc32(image).to_le_bytes());
        let mut commit = [0; COMMIT_BYTES];
        commit[..8].copy_from_slice(COMMIT_MAGIC);
        commit[8..12].copy_from_slice(&crc32(&fields).to_le_bytes());

        // Keep the other file intact. Invalidate this slot before reusing its data blocks.
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&self.slots[slot])?;
        file.write_all(&[0; HEADER_BYTES])?;
        file.sync_all()?;
        file.rewind()?;
        file.write_all(&fields)?;
        file.seek(SeekFrom::Start(HEADER_BYTES as u64))?;
        file.write_all(image)?;
        file.sync_all()?;
        file.seek(SeekFrom::Start(RECORD_BYTES as u64))?;
        file.write_all(&commit)?;
        file.sync_all()?;
        Ok(())
    }
}

pub(crate) fn launcher(id: UserAppId) -> PathBuf {
    Path::new(filesystem::ROOT)
        .join("usr/bin")
        .join(id.as_str())
}

fn create_launcher(id: UserAppId) -> io::Result<()> {
    filesystem::ensure(&launcher(id), &format!("/bin/apps run {}\n", id.as_str()))
}
