//! Persistent records and the shared filesystem for built-in apps and services.
use std::{error::Error, io, path::Path, sync::Mutex};

pub(in crate::os) use crate::drivers::volume::crc32;
use crate::drivers::{nvs::Nvs, volume::Volume};
use mintley::os::{
    filesystem,
    keyboard::Locale,
    runtime::TimerStorage,
    timer::{SNAPSHOT_LEN, Timer},
};

const FOCUS_KEY: &str = "focus";

pub(crate) type Preferences = mintley::os::preferences::Preferences<Nvs>;

struct Mount {
    volume: Option<Volume>,
    ready: bool,
}

static DATA: Mutex<Mount> = Mutex::new(Mount {
    volume: None,
    ready: false,
});

pub(in crate::os) fn mount_data() -> Result<&'static Path, Box<dyn Error>> {
    let mut mount = DATA
        .lock()
        .map_err(|_| io::Error::other("volume lock poisoned"))?;
    let root = match &mount.volume {
        Some(volume) => volume.root(),
        None => mount.volume.insert(Volume::mount()?).root(),
    };
    // A failed provision can be retried without remounting the flash.
    if !mount.ready {
        filesystem::provision(Path::new(filesystem::ROOT), super::shell::names())?;
        mount.ready = true;
    }
    Ok(root)
}

pub(super) fn capacity() -> mintley::os::resources::Capacity {
    DATA.lock()
        .ok()
        .and_then(|mount| mount.volume.as_ref().map(Volume::capacity))
        .unwrap_or_default()
}

pub struct FlashStorage(Preferences);

impl FlashStorage {
    pub fn open() -> io::Result<Self> {
        // Check before initializing NVS or touching an unrecognized filesystem.
        #[cfg(feature = "trmnl-x")]
        Volume::validate_layout()?;
        Nvs::init().map_err(io::Error::other)?;
        Preferences::open("mintley").map(Self)
    }
}

impl TimerStorage for FlashStorage {
    type Error = io::Error;

    fn load(&self) -> io::Result<Timer> {
        let Some(bytes) = self.0.key(FOCUS_KEY).get::<[u8; SNAPSHOT_LEN]>()? else {
            return Ok(Timer::default());
        };
        Timer::from_snapshot(&bytes).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "invalid focus timer snapshot in NVS",
            )
        })
    }

    fn save(&mut self, timer: &Timer) -> io::Result<()> {
        self.0.key(FOCUS_KEY).set(timer.snapshot()).map(|_| ())
    }
}

pub struct NavigationSettings;

pub struct TimeFormatSettings;

pub fn hostname() -> mintley::api::native::hostname::Hostname {
    Preferences::open("mintley")
        .and_then(|prefs| prefs.key("hostname").get())
        .ok()
        .flatten()
        .unwrap_or_else(|| {
            use mintley::api::native::hostname::Hostname;
            if cfg!(feature = "trmnl-x") {
                Hostname::for_device("TRMNL X")
            } else {
                Hostname::default()
            }
        })
}

pub fn save_hostname(name: mintley::api::native::hostname::Hostname) -> io::Result<()> {
    Preferences::open("mintley")?
        .key("hostname")
        .set(name)
        .map(drop)
}

impl TimeFormatSettings {
    pub fn twelve_hour() -> bool {
        Preferences::open("mintley")
            .and_then(|prefs| prefs.key("clock_12h").get::<bool>())
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    pub fn save(twelve_hour: bool) -> io::Result<()> {
        Preferences::open("mintley")?
            .key("clock_12h")
            .set(twelve_hour)
            .map(drop)
    }
}

pub fn home_layout() -> mintley::os::home::Layout {
    Preferences::open("mintley")
        .and_then(|prefs| prefs.key("home_widgets").get())
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub fn save_home(layout: mintley::os::home::Layout) -> io::Result<()> {
    Preferences::open("mintley")?
        .key("home_widgets")
        .set(layout)
        .map(drop)
}

pub fn clock_state() -> mintley::apps::clock::State {
    Preferences::open("mintley")
        .and_then(|prefs| prefs.key("clock_state").get())
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub fn save_clock(state: mintley::apps::clock::State) -> io::Result<()> {
    Preferences::open("mintley")?
        .key("clock_state")
        .set(state)
        .map(drop)
}

pub fn startup() -> mintley::os::apps::Startup {
    Preferences::open("mintley")
        .and_then(|prefs| prefs.key("startup").get())
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub fn save_startup(app: mintley::os::apps::Startup) -> io::Result<()> {
    Preferences::open("mintley")?
        .key("startup")
        .set(app)
        .map(drop)
}

impl NavigationSettings {
    const KEY: &str = "hide_nav";

    pub fn hidden() -> bool {
        Preferences::open("mintley")
            .and_then(|prefs| prefs.key(Self::KEY).get::<bool>())
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    pub fn save(hidden: bool) -> io::Result<()> {
        Preferences::open("mintley")?
            .key(Self::KEY)
            .set(hidden)
            .map(|_| ())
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
