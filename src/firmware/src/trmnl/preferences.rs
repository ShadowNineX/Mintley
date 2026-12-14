use std::io;

use crate::os::Preferences;
use mintley::apps::trmnl::wire::Source;
use mintley::os::display::Rotation;

const SOURCE_KEY: &str = "trmnl_source";
const INTERVAL_KEY: &str = "trmnl_local";
const FULLSCREEN_KEY: &str = "trmnl_full";
const BACKGROUND_KEY: &str = "trmnl_bg";
const ROTATION_KEY: &str = "trmnl_rot";

pub(super) struct TrmnlPreferences {
    store: Option<Preferences>,
    pub(super) source: Source,
    pub(super) local_seconds: u32,
    pub(super) fullscreen: bool,
    pub(super) background: bool,
    pub(super) rotation: Rotation,
}

impl TrmnlPreferences {
    pub(super) fn open() -> Self {
        // These keys are kept in the existing namespace across firmware updates.
        let store = Preferences::open("mintley").ok();
        let byte = |key| {
            store
                .as_ref()
                .and_then(|store| store.key(key).get::<u8>().ok().flatten())
        };
        let source = byte(SOURCE_KEY).unwrap_or_default();
        let local_seconds = store
            .as_ref()
            .and_then(|store| store.key(INTERVAL_KEY).get::<u32>().ok().flatten())
            .unwrap_or(900);
        let flag = |name| {
            store
                .as_ref()
                .and_then(|store| store.key(name).get::<bool>().ok().flatten())
                .unwrap_or_default()
        };
        let fullscreen = flag(FULLSCREEN_KEY);
        let background = flag(BACKGROUND_KEY);
        let rotation = byte(ROTATION_KEY)
            .and_then(|index| Rotation::ALL.get(usize::from(index)).copied())
            .unwrap_or_default();
        Self {
            store,
            source: Source::ALL
                .get(usize::from(source))
                .copied()
                .unwrap_or_default(),
            local_seconds: local_seconds.clamp(300, 86400),
            fullscreen,
            background,
            rotation,
        }
    }

    fn store(&self) -> io::Result<&Preferences> {
        self.store
            .as_ref()
            .ok_or_else(|| io::Error::other("TRMNL settings unavailable"))
    }

    pub(super) fn save_source(&mut self, source: Source) -> io::Result<()> {
        let index = Source::ALL.iter().position(|&item| item == source).unwrap();
        self.store()?.key(SOURCE_KEY).set(index as u8)?;
        self.source = source;
        Ok(())
    }

    pub(super) fn save_interval(&mut self, seconds: u32) -> io::Result<()> {
        self.local_seconds = self.store()?.key(INTERVAL_KEY).set(seconds)?;
        Ok(())
    }

    pub(super) fn save_fullscreen(&mut self, fullscreen: bool) -> io::Result<()> {
        self.fullscreen = self.store()?.key(FULLSCREEN_KEY).set(fullscreen)?;
        Ok(())
    }

    pub(super) fn save_background(&mut self, enabled: bool) -> io::Result<()> {
        self.background = self.store()?.key(BACKGROUND_KEY).set(enabled)?;
        Ok(())
    }

    pub(super) fn save_rotation(&mut self, rotation: Rotation) -> io::Result<()> {
        self.store()?.key(ROTATION_KEY).set(rotation as u8)?;
        self.rotation = rotation;
        Ok(())
    }
}
