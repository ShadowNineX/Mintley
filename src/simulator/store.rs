use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use mintley::os::{
    runtime::TimerStorage,
    timer::{SNAPSHOT_LEN, Timer},
};

pub struct Store {
    path: PathBuf,
    _lock: File,
}

impl Store {
    pub fn navigation_hidden(&self) -> bool {
        fs::read(suffixed(&self.path, ".hide-nav")).is_ok_and(|value| value == b"1")
    }

    pub fn save_navigation(&self, hidden: bool) -> io::Result<()> {
        fs::write(
            suffixed(&self.path, ".hide-nav"),
            if hidden { b"1" } else { b"0" },
        )
    }

    pub fn open(path: PathBuf) -> io::Result<Self> {
        if path.file_name().is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a state file path",
            ));
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(suffixed(&path, ".lock"))?;
        lock.try_lock().map_err(|error| {
            let error = io::Error::from(error);
            io::Error::new(
                error.kind(),
                format!("could not lock {}: {error}", path.display()),
            )
        })?;
        Ok(Self { path, _lock: lock })
    }
}

impl TimerStorage for Store {
    type Error = io::Error;

    fn load(&self) -> io::Result<Timer> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Timer::default()),
            Err(error) => return Err(error),
        };
        let mut bytes = Vec::new();
        file.take((SNAPSHOT_LEN + 1) as u64)
            .read_to_end(&mut bytes)?;
        Timer::from_snapshot(&bytes).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("invalid timer state in {}", self.path.display()),
            )
        })
    }

    fn save(&mut self, timer: &Timer) -> io::Result<()> {
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let scratch = suffixed(
            &self.path,
            &format!(".{}-{}.tmp", std::process::id(), timestamp.as_nanos()),
        );
        let mut file = File::create_new(&scratch)?;
        let write_result = file
            .write_all(&timer.snapshot())
            .and_then(|()| file.sync_all());
        drop(file);

        let result = write_result.and_then(|()| fs::rename(&scratch, &self.path));
        if result.is_err() {
            let _ = fs::remove_file(scratch);
        }
        result
    }
}

fn suffixed(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    name.into()
}

#[cfg(test)]
#[path = "../../tests/simulator/store.rs"]
mod tests;
