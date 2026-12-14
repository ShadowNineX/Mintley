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
    pub fn clock_state(&self) -> mintley::apps::clock::State {
        read_clock(&suffixed(&self.path, ".alarms")).unwrap_or_default()
    }

    pub fn save_clock(&self, state: mintley::apps::clock::State) -> io::Result<()> {
        if read_clock(&suffixed(&self.path, ".alarms")) == Some(state) {
            return Ok(());
        }
        let target = suffixed(&self.path, ".alarms");
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?;
        let scratch = suffixed(
            &target,
            &format!(".{}-{}.tmp", std::process::id(), stamp.as_nanos()),
        );
        let mut file = File::create_new(&scratch)?;
        let write = file
            .write_all(state.encode_text().as_bytes())
            .and_then(|()| file.sync_all());
        drop(file);
        let result = write.and_then(|()| fs::rename(&scratch, &target));
        if result.is_err() {
            let _ = fs::remove_file(scratch);
        }
        result
    }

    pub fn home_layout(&self) -> mintley::os::home::Layout {
        fs::read_to_string(suffixed(&self.path, ".home"))
            .ok()
            .and_then(|s| mintley::os::home::Layout::parse(&s))
            .unwrap_or_default()
    }

    pub fn save_home(&self, layout: mintley::os::home::Layout) -> io::Result<()> {
        fs::write(suffixed(&self.path, ".home"), layout.encode_text())
    }
    pub fn startup(&self) -> mintley::os::apps::Startup {
        fs::read_to_string(suffixed(&self.path, ".startup"))
            .ok()
            .and_then(|s| mintley::os::apps::Startup::parse(&s))
            .unwrap_or_default()
    }

    pub fn save_startup(&self, app: mintley::os::apps::Startup) -> io::Result<()> {
        fs::write(suffixed(&self.path, ".startup"), app.token())
    }

    pub fn hostname(&self) -> mintley::api::native::hostname::Hostname {
        fs::read_to_string(suffixed(&self.path, ".hostname"))
            .ok()
            .and_then(|name| mintley::api::native::hostname::Hostname::parse(&name))
            .unwrap_or_default()
    }

    pub fn save_hostname(&self, name: &mintley::api::native::hostname::Hostname) -> io::Result<()> {
        fs::write(suffixed(&self.path, ".hostname"), name.display())
    }
    pub fn navigation_hidden(&self) -> bool {
        fs::read(suffixed(&self.path, ".hide-nav")).is_ok_and(|value| value == b"1")
    }

    pub fn twelve_hour(&self) -> bool {
        fs::read(suffixed(&self.path, ".clock-12h")).is_ok_and(|value| value == b"1")
    }

    pub fn save_twelve_hour(&self, enabled: bool) -> io::Result<()> {
        let path = suffixed(&self.path, ".clock-12h");
        let value: &[u8] = if enabled { b"1" } else { b"0" };
        if fs::read(&path).is_ok_and(|current| current == value) {
            return Ok(());
        }
        fs::write(path, value)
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

fn read_clock(path: &Path) -> Option<mintley::apps::clock::State> {
    let mut text = String::new();
    File::open(path)
        .ok()?
        .take(129)
        .read_to_string(&mut text)
        .ok()?;
    mintley::apps::clock::State::parse(&text)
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
