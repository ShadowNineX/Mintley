use std::{ffi::CStr, io};

use mintley_core::{
    keyboard::Locale,
    runtime::TimerStorage,
    timer::{SNAPSHOT_LEN, Timer},
};
use mintley_esp_drivers::{EspError, nvs::Nvs};

const NAMESPACE: &CStr = c"mintley";
const FOCUS_KEY: &CStr = c"focus";
const KEYBOARD_LOCALE_KEY: &CStr = c"keyboard_locale";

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

pub struct KeyboardSettings(Nvs);

impl KeyboardSettings {
    pub fn open() -> Result<Self, EspError> {
        Nvs::open(NAMESPACE).map(Self)
    }

    pub fn load(&self) -> Result<Locale, EspError> {
        Ok(match self.0.read_u8(KEYBOARD_LOCALE_KEY)? {
            Some(1) => Locale::Swedish,
            _ => Locale::Us,
        })
    }

    pub fn save(&self, locale: Locale) -> Result<(), EspError> {
        let value = match locale {
            Locale::Us => 0,
            Locale::Swedish => 1,
        };
        self.0.write_u8(KEYBOARD_LOCALE_KEY, value)
    }
}
