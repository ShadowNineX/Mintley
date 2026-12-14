//! Installation-bound permission persistence. The package slot and its policy
//! use the same version, so staging a replacement cannot alter the live grants.
use mintley_core::{
    permissions::{Grants, Installation},
    preferences::{Backend, Preferences, Record},
};
use sha2::{Digest, Sha256};
use std::io;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Subject {
    pub identity: Installation,
    pub version: u64,
    pub declared: u16,
    pub services: u16,
}

impl Subject {
    pub fn identifier(self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(b"mintley-app-identifier-v1");
        hash.update(self.identity);
        hash.finalize().into()
    }

    fn key(self) -> String {
        let mut hash = Sha256::new();
        hash.update(b"mintley-grants-v1");
        hash.update(self.identity);
        hash.update(self.version.to_le_bytes());
        let hash = hash.finalize();
        // ESP NVS names are limited to 15 bytes. Full identity is checked on read.
        hash[..7].iter().map(|b| format!("{b:02x}")).collect()
    }
}

pub struct Store<B>(Preferences<B>);

// NVS only has room for a truncated hash in the key. Bind the value to the
// full version and installation too, before trusting any of its decisions.
struct Saved {
    version: u64,
    grants: Grants,
}

impl Record for Saved {
    const MAX_BYTES: usize = 8 + Grants::MAX_BYTES;

    fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.version.to_le_bytes());
        self.grants.encode(out);
    }

    fn decode(bytes: &[u8]) -> Option<Self> {
        let (version, grants) = bytes.split_first_chunk::<8>()?;
        Some(Self {
            version: u64::from_le_bytes(*version),
            grants: Grants::decode(grants)?,
        })
    }
}

impl<B: Backend> Store<B> {
    pub fn open() -> io::Result<Self> {
        Preferences::open("permissions").map(Self)
    }

    pub fn load(&self, app: Subject) -> io::Result<Grants> {
        let Some(Saved {
            version,
            mut grants,
        }) = self.0.key(&app.key()).get::<Saved>()?
        else {
            return Ok(Grants::new(app.identity, app.declared));
        };
        if version != app.version || grants.identity != app.identity {
            return Err(io::Error::other("permission record mismatch"));
        }
        grants.reconcile(app.identity, app.declared);
        Ok(grants)
    }

    pub fn save(&self, app: Subject, grants: &Grants) -> io::Result<()> {
        if app.identity != grants.identity || app.declared != grants.policy(false).declared {
            return Err(io::Error::other("wrong permission owner"));
        }
        self.0
            .key(&app.key())
            .set(Saved {
                version: app.version,
                grants: grants.clone(),
            })
            .map(drop)
    }

    pub fn stage(&self, old: Subject, new: Subject) -> io::Result<()> {
        if old.identity != new.identity || old.version >= new.version {
            return Err(io::Error::other("invalid permission migration"));
        }
        let mut grants = self.load(old)?;
        grants.reconcile(new.identity, new.declared);
        self.save(new, &grants)
    }

    pub fn remove(&self, app: Subject) -> io::Result<()> {
        self.0.key(&app.key()).remove()
    }
}

#[cfg(test)]
#[path = "../../tests/services/access.rs"]
mod tests;
