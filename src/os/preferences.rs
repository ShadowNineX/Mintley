//! Typed settings for built-in apps and services. A record is a single commit.
use std::io;

pub use mintley_api::native::preferences::{Format, Record};

/// Platform implementations own handles, flash commits and native scalar types.
pub trait Backend: Sized {
    fn open(namespace: &str) -> io::Result<Self>;
    fn read(&self, name: &str, format: Format, output: &mut [u8]) -> io::Result<Option<usize>>;
    fn write(&self, name: &str, format: Format, bytes: &[u8]) -> io::Result<()>;
    fn remove(&self, name: &str) -> io::Result<()>;
}

pub struct Preferences<B>(B);

impl<B: Backend> Preferences<B> {
    pub fn open(namespace: &str) -> io::Result<Self> {
        B::open(namespace).map(Self)
    }

    pub fn key<'a>(&'a self, name: &'a str) -> Key<'a, B> {
        Key {
            backend: &self.0,
            name,
        }
    }
}

pub struct Key<'a, B> {
    backend: &'a B,
    name: &'a str,
}

struct Buffer(Vec<u8>);
impl Drop for Buffer {
    fn drop(&mut self) {
        self.0.fill(0);
    }
}

impl<B: Backend> Key<'_, B> {
    pub fn get<T: Record>(&self) -> io::Result<Option<T>> {
        let mut bytes = Buffer(vec![0; T::MAX_BYTES]);
        let Some(len) = self.backend.read(self.name, T::FORMAT, &mut bytes.0)? else {
            return Ok(None);
        };
        let value =
            bytes.0.get(..len).and_then(T::decode).ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "Invalid stored setting")
            })?;
        Ok(Some(value))
    }

    /// Use the default only for a missing key. Read failures still propagate.
    pub fn get_or<T: Record>(&self, default: T) -> io::Result<T> {
        Ok(self.get()?.unwrap_or(default))
    }

    /// Return the verified value so callers can update RAM only after success.
    pub fn set<T: Record>(&self, value: T) -> io::Result<T> {
        let mut bytes = Buffer(Vec::with_capacity(T::MAX_BYTES));
        value.encode(&mut bytes.0);
        if bytes.0.len() > T::MAX_BYTES {
            return Err(io::Error::other("Setting too large"));
        }
        let mut check = Buffer(vec![0; T::MAX_BYTES]);
        let matches = |buf: &mut [u8]| -> io::Result<bool> {
            let len = self.backend.read(self.name, T::FORMAT, buf)?;
            Ok(len == Some(bytes.0.len()) && buf.starts_with(&bytes.0))
        };
        if !matches(&mut check.0)? {
            self.backend.write(self.name, T::FORMAT, &bytes.0)?;
            if !matches(&mut check.0)? {
                return Err(io::Error::other("Stored setting did not verify"));
            }
        }
        Ok(value)
    }

    pub fn remove(&self) -> io::Result<()> {
        self.backend.remove(self.name)
    }
}

#[cfg(test)]
#[path = "../../tests/os/preferences.rs"]
mod tests;
