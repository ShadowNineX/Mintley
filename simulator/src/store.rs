use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use mintley_core::{
    runtime::TimerStorage,
    timer::{SNAPSHOT_LEN, Timer},
};

pub struct Store {
    path: PathBuf,
    _lock: File,
}

impl Store {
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
mod tests {
    use super::*;
    use mintley_core::timer::{Command, SESSION_MS, View};

    struct TestDir(PathBuf);

    impl TestDir {
        fn new() -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("mintley-test-{}-{nanos}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }

        fn state(&self) -> PathBuf {
            self.0.join("focus.state")
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            let _ = fs::remove_file(self.state());
            let _ = fs::remove_file(suffixed(&self.state(), ".lock"));
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn running_timer_advances_through_sleep_and_restart() {
        let dir = TestDir::new();
        let mut store = Store::open(dir.state()).unwrap();
        let mut timer = store.load().unwrap();
        assert_eq!(timer.view(0), View::Ready);
        timer.update(10, Some(Command::Start));
        store.save(&timer).unwrap();

        // Simulated sleep reloads the same snapshot at a later time.
        assert_eq!(store.load().unwrap().view(120_010), View::Running(23));
        drop(store);

        let mut store = Store::open(dir.state()).unwrap();
        let mut timer = store.load().unwrap();
        assert!(timer.update(SESSION_MS + 10, None));
        assert_eq!(timer.view(SESSION_MS + 10), View::Finished);
        store.save(&timer).unwrap();
        assert_eq!(store.load().unwrap().view(0), View::Finished);
    }

    #[test]
    fn paused_timer_and_reset_survive_restart() {
        let dir = TestDir::new();
        {
            let mut store = Store::open(dir.state()).unwrap();
            let mut timer = store.load().unwrap();
            timer.update(0, Some(Command::Start));
            store.save(&timer).unwrap();
            timer.update(120_000, Some(Command::Pause));
            store.save(&timer).unwrap();
        }
        let mut store = Store::open(dir.state()).unwrap();
        let mut timer = store.load().unwrap();
        assert_eq!(timer.view(SESSION_MS * 10), View::Paused(23));
        timer.update(SESSION_MS * 10, Some(Command::Reset));
        store.save(&timer).unwrap();
        drop(store);
        assert_eq!(
            Store::open(dir.state()).unwrap().load().unwrap(),
            Timer::default()
        );
    }

    #[test]
    fn corrupt_state_is_left_intact_and_open_store_is_exclusive() {
        let dir = TestDir::new();
        fs::write(dir.state(), b"invalid").unwrap();
        let store = Store::open(dir.state()).unwrap();
        assert_eq!(store.load().unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(Store::open(dir.state()).is_err());
        assert_eq!(fs::read(dir.state()).unwrap(), b"invalid");
    }
}
