use std::{ffi::CStr, io};

use crate::drivers::{EspError, nvs::Nvs};
use mintley::os::{
    filesystem,
    keyboard::Locale,
    runtime::TimerStorage,
    timer::{SNAPSHOT_LEN, Timer},
};

const NAMESPACE: &CStr = c"mintley";
const FOCUS_KEY: &CStr = c"focus";

pub struct FlashStorage(Nvs);

impl FlashStorage {
    pub fn open() -> Result<Self, EspError> {
        Nvs::init()?;
        Nvs::open(NAMESPACE).map(Self)
    }
}

impl TimerStorage for FlashStorage {
    type Error = io::Error;

    fn load(&self) -> io::Result<Timer> {
        let mut bytes = [0; SNAPSHOT_LEN];
        let Some(len) = self
            .0
            .read_blob(FOCUS_KEY, &mut bytes)
            .map_err(io::Error::other)?
        else {
            return Ok(Timer::default());
        };
        Timer::from_snapshot(&bytes[..len]).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid focus timer snapshot in NVS",
            )
        })
    }

    fn save(&mut self, timer: &Timer) -> io::Result<()> {
        self.0
            .write_blob(FOCUS_KEY, &timer.snapshot())
            .map_err(io::Error::other)
    }
}

pub struct KeyboardSettings;

impl KeyboardSettings {
    const FILE: &str = "/etc/keyboard";

    pub fn load() -> io::Result<Locale> {
        use std::io::Read;
        let mut bytes = [0; 8];
        let count = std::fs::File::open(filesystem::path(Self::FILE)?)?.read(&mut bytes)?;
        match bytes[..count].trim_ascii() {
            b"us" => Ok(Locale::Us),
            b"sv" => Ok(Locale::Swedish),
            _ => Err(io::Error::other("expected us or sv in /etc/keyboard")),
        }
    }

    pub fn save(locale: Locale) -> io::Result<()> {
        std::fs::write(
            filesystem::path(Self::FILE)?,
            match locale {
                Locale::Us => b"us\n",
                Locale::Swedish => b"sv\n",
            },
        )
    }
}
