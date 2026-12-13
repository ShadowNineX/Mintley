use super::*;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
};

#[derive(Default)]
struct Memory {
    values: RefCell<BTreeMap<String, Vec<u8>>>,
    writes: Cell<usize>,
    fail_reads: Cell<bool>,
    discard: Cell<bool>,
}

impl Backend for Memory {
    fn open(_: &str) -> io::Result<Self> {
        Ok(Self::default())
    }

    fn read(&self, key: &str, _: Format, output: &mut [u8]) -> io::Result<Option<usize>> {
        if self.fail_reads.get() {
            return Err(io::Error::other("Read failed"));
        }
        let values = self.values.borrow();
        let Some(value) = values.get(key) else {
            return Ok(None);
        };
        let len = output.len().min(value.len());
        output[..len].copy_from_slice(&value[..len]);
        Ok(Some(value.len()))
    }

    fn write(&self, key: &str, _: Format, bytes: &[u8]) -> io::Result<()> {
        self.writes.set(self.writes.get() + 1);
        if !self.discard.get() {
            self.values
                .borrow_mut()
                .insert(key.into(), bytes.to_owned());
        }
        Ok(())
    }

    fn remove(&self, key: &str) -> io::Result<()> {
        self.values.borrow_mut().remove(key);
        Ok(())
    }
}

#[test]
fn restores_records_and_skips_identical_writes() -> io::Result<()> {
    let prefs = Preferences::<Memory>::open("reader")?;
    let fullscreen = prefs.key("fullscreen");
    assert!(!fullscreen.get_or(false)?);
    assert!(fullscreen.set(true)?);
    fullscreen.set(true)?;
    assert_eq!(prefs.0.writes.get(), 1);
    prefs.key("interval").set(900u32)?;
    prefs.key("name").set("Läsare".to_string())?;
    assert_eq!(prefs.key("interval").get()?, Some(900u32));
    assert_eq!(
        prefs.key("name").get::<String>()?.as_deref(),
        Some("Läsare")
    );
    fullscreen.remove()?;
    fullscreen.remove()?;
    assert_eq!(fullscreen.get::<bool>()?, None);
    Ok(())
}

#[test]
fn defaults_do_not_mask_corruption_or_io_errors() -> io::Result<()> {
    let prefs = Preferences::<Memory>::open("reader")?;
    let key = prefs.key("test");
    key.set(2u8)?;
    assert_eq!(
        key.get_or(false).unwrap_err().kind(),
        io::ErrorKind::InvalidData
    );
    assert!(key.set("a".repeat(513)).is_err());
    prefs.0.discard.set(true);
    assert!(key.set(3u8).is_err());
    assert_eq!(key.get::<u8>()?, Some(2));
    prefs.0.fail_reads.set(true);
    assert!(key.get_or(false).is_err());
    assert!(key.set(false).is_err());
    assert_eq!(prefs.0.writes.get(), 2);
    Ok(())
}
