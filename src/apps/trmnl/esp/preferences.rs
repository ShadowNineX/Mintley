use std::ffi::CStr;

use crate::drivers::{EspError, nvs::Nvs};
use mintley::apps::trmnl::wire::Source;
use mintley::os::display::Rotation;

const SOURCE_KEY: &CStr = c"trmnl_source";
const INTERVAL_KEY: &CStr = c"trmnl_local";
const FULLSCREEN_KEY: &CStr = c"trmnl_full";
const BACKGROUND_KEY: &CStr = c"trmnl_bg";
const ROTATION_KEY: &CStr = c"trmnl_rot";

pub(super) struct TrmnlPreferences {
    store: Option<Nvs>,
    pub(super) source: Source,
    pub(super) local_seconds: u32,
    pub(super) fullscreen: bool,
    pub(super) background: bool,
    pub(super) rotation: Rotation,
}

impl TrmnlPreferences {
    pub(super) fn open() -> Self {
        // These keys are kept in the existing namespace across firmware updates.
        let store = Nvs::open(c"mintley").ok();
        let (source, local_seconds, fullscreen) = if let Some(store) = &store {
            (
                store.read_u8(SOURCE_KEY).ok().flatten().unwrap_or(0),
                store.read_u32(INTERVAL_KEY).ok().flatten().unwrap_or(900),
                store.read_u8(FULLSCREEN_KEY).ok().flatten().unwrap_or(0),
            )
        } else {
            (0, 900, 0)
        };
        let background = store
            .as_ref()
            .and_then(|store| store.read_u8(BACKGROUND_KEY).ok().flatten())
            == Some(1);
        let rotation = store
            .as_ref()
            .and_then(|store| store.read_u8(ROTATION_KEY).ok().flatten())
            .and_then(|index| Rotation::ALL.get(usize::from(index)).copied())
            .unwrap_or_default();
        Self {
            store,
            source: Source::ALL
                .get(usize::from(source))
                .copied()
                .unwrap_or_default(),
            local_seconds: local_seconds.clamp(300, 86400),
            fullscreen: fullscreen != 0,
            background,
            rotation,
        }
    }

    pub(super) fn save_source(&mut self, source: Source) -> Result<(), EspError> {
        if let Some(store) = &self.store {
            let index = Source::ALL.iter().position(|&item| item == source).unwrap();
            store.write_u8(SOURCE_KEY, index as u8)?;
        }
        self.source = source;
        Ok(())
    }

    pub(super) fn save_interval(&mut self, seconds: u32) -> Result<(), EspError> {
        if let Some(store) = &self.store {
            store.write_u32(INTERVAL_KEY, seconds)?;
        }
        self.local_seconds = seconds;
        Ok(())
    }

    pub(super) fn save_fullscreen(&mut self, fullscreen: bool) -> Result<(), EspError> {
        if let Some(store) = &self.store {
            store.write_u8(FULLSCREEN_KEY, u8::from(fullscreen))?;
        }
        self.fullscreen = fullscreen;
        Ok(())
    }

    pub(super) fn save_background(&mut self, enabled: bool) -> Result<(), EspError> {
        if let Some(store) = &self.store {
            store.write_u8(BACKGROUND_KEY, u8::from(enabled))?;
        }
        self.background = enabled;
        Ok(())
    }

    pub(super) fn save_rotation(&mut self, rotation: Rotation) -> Result<(), EspError> {
        if let Some(store) = &self.store {
            store.write_u8(ROTATION_KEY, rotation as u8)?;
        }
        self.rotation = rotation;
        Ok(())
    }
}
