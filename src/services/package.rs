//! Bound encoded and decoded sizes independently and accept just one gzip member.
mod upload;
pub use upload::Upload;

use super::apps::{Failure, MAX_MODULE_BYTES};
use flate2::{Compression, bufread::GzDecoder, write::GzEncoder};
use std::{
    borrow::Cow,
    io::{Read, Write},
};

pub fn decode(bytes: &[u8]) -> Result<Cow<'_, [u8]>, Failure> {
    if bytes.is_empty() || bytes.len() > MAX_MODULE_BYTES {
        return Err(Failure::Invalid);
    }
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut decoder = GzDecoder::new(bytes);
    let mut image = Vec::new();
    image
        .try_reserve_exact(MAX_MODULE_BYTES + 1)
        .map_err(|_| Failure::Memory)?;
    decoder
        .by_ref()
        .take((MAX_MODULE_BYTES + 1) as u64)
        .read_to_end(&mut image)
        .map_err(|_| Failure::Invalid)?;
    if image.is_empty() || image.len() > MAX_MODULE_BYTES || !decoder.get_ref().is_empty() {
        return Err(Failure::Invalid);
    }
    Ok(Cow::Owned(image))
}

/// Tiny or incompressible modules are smaller in their original representation.
pub fn pack(image: &[u8]) -> Result<Cow<'_, [u8]>, Failure> {
    if image.is_empty() || image.len() > MAX_MODULE_BYTES {
        return Err(Failure::Invalid);
    }
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(image).map_err(|_| Failure::Storage)?;
    let bytes = encoder.finish().map_err(|_| Failure::Storage)?;
    Ok(if bytes.len() < image.len() {
        Cow::Owned(bytes)
    } else {
        Cow::Borrowed(image)
    })
}

#[cfg(test)]
#[path = "../../tests/os/package.rs"]
mod tests;

/// Maximum encoded package size, including signed metadata.
pub const MAX_PACKAGE_BYTES: usize = MAX_MODULE_BYTES + 160;
const MAGIC: &[u8; 8] = b"MINTPKG1";
const DEV_MAGIC: &[u8; 8] = b"MINTDEV1";
const DEV_HEADER: usize = 44;
const PREFIX: usize = 76;
const HEADER: usize = PREFIX + 64;

/// Authenticated package declarations. Unknown permission bits are rejected.
pub struct Signed<'a> {
    pub id: crate::apps::UserAppId,
    pub version: u64,
    pub permissions: u16,
    pub services: u16,
    pub signer: [u8; 32],
    pub image: &'a [u8],
}

/// Development declarations are untrusted; only Signed has a publisher key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Kind {
    Signed([u8; 32]),
    Development([u8; 32]),
    Legacy,
}

/// One verified, decompressed package for the installer and runtime.
pub struct Parsed {
    pub id: Option<crate::apps::UserAppId>,
    pub version: u64,
    pub permissions: u16,
    pub services: u16,
    pub image: Vec<u8>,
    pub kind: Kind,
}

pub fn parse(bytes: &[u8]) -> Result<Parsed, Failure> {
    if let Some(signed) = verify(bytes)? {
        return Ok(Parsed {
            id: Some(signed.id),
            version: signed.version,
            permissions: signed.permissions,
            services: signed.services,
            image: decode(signed.image)?.into_owned(),
            kind: Kind::Signed(signed.signer),
        });
    }
    if bytes.starts_with(DEV_MAGIC) {
        if bytes.len() < DEV_HEADER || bytes.len() > MAX_PACKAGE_BYTES {
            return Err(Failure::Invalid);
        }
        let id_bytes = &bytes[8..28];
        let end = id_bytes.iter().position(|&b| b == 0).unwrap_or(20);
        if id_bytes[end..].iter().any(|&b| b != 0) {
            return Err(Failure::Invalid);
        }
        let id = core::str::from_utf8(&id_bytes[..end])
            .ok()
            .and_then(crate::apps::UserAppId::parse)
            .ok_or(Failure::Invalid)?;
        let version = u64::from_le_bytes(bytes[28..36].try_into().unwrap());
        let permissions = u16::from_le_bytes(bytes[36..38].try_into().unwrap());
        let services = u16::from_le_bytes(bytes[38..40].try_into().unwrap());
        let len = u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize;
        if version == 0
            || permissions & !0xff != 0
            || len == 0
            || len > MAX_MODULE_BYTES
            || DEV_HEADER.checked_add(len) != Some(bytes.len())
        {
            return Err(Failure::Invalid);
        }
        let image = decode(&bytes[DEV_HEADER..])?.into_owned();
        let fingerprint = development_fingerprint(id, version, permissions, services, &image);
        return Ok(Parsed {
            id: Some(id),
            version,
            permissions,
            services,
            image,
            kind: Kind::Development(fingerprint),
        });
    }
    Ok(Parsed {
        id: None,
        version: 0,
        permissions: 0,
        services: 0,
        image: decode(bytes)?.into_owned(),
        kind: Kind::Legacy,
    })
}

fn development_fingerprint(
    id: crate::apps::UserAppId,
    version: u64,
    permissions: u16,
    services: u16,
    image: &[u8],
) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"mintley-development-v1\0");
    hash.update([id.as_str().len() as u8]);
    hash.update(id.as_str().as_bytes());
    hash.update(version.to_le_bytes());
    hash.update(permissions.to_le_bytes());
    hash.update(services.to_le_bytes());
    hash.update(image);
    hash.finalize().into()
}

/// Encode explicitly unsigned declarations for local development.
pub fn develop(
    id: crate::apps::UserAppId,
    version: u64,
    permissions: u16,
    services: u16,
    image: &[u8],
) -> Result<Vec<u8>, Failure> {
    if version == 0 || permissions & !0xff != 0 {
        return Err(Failure::Invalid);
    }
    decode(image)?;
    let mut header = [0; DEV_HEADER];
    header[..8].copy_from_slice(DEV_MAGIC);
    header[8..8 + id.as_str().len()].copy_from_slice(id.as_str().as_bytes());
    header[28..36].copy_from_slice(&version.to_le_bytes());
    header[36..38].copy_from_slice(&permissions.to_le_bytes());
    header[38..40].copy_from_slice(&services.to_le_bytes());
    header[40..44].copy_from_slice(&(image.len() as u32).to_le_bytes());
    let mut result = Vec::with_capacity(DEV_HEADER + image.len());
    result.extend_from_slice(&header);
    result.extend_from_slice(image);
    Ok(result)
}

/// Enforce publisher continuity and version monotonicity on replacement.
pub fn check_update(id: crate::apps::UserAppId, old: &[u8], new: &[u8]) -> Result<bool, Failure> {
    let old = parse(old)?;
    let new = parse(new)?;
    if new.id.is_some_and(|new_id| new_id != id) || old.id.is_some_and(|old_id| old_id != id) {
        return Err(Failure::Invalid);
    }
    if let Kind::Signed(old_key) = old.kind {
        if !matches!(new.kind, Kind::Signed(key) if key == old_key) || new.version <= old.version {
            return Err(Failure::Invalid);
        }
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Recognize and verify a package. Non-packages are legacy development images.
pub fn verify(bytes: &[u8]) -> Result<Option<Signed<'_>>, Failure> {
    use ed25519_dalek::{Signature, VerifyingKey};
    if !bytes.starts_with(MAGIC) {
        return Ok(None);
    }
    if bytes.len() < HEADER || bytes.len() > MAX_PACKAGE_BYTES {
        return Err(Failure::Invalid);
    }
    let id_bytes = &bytes[8..28];
    let end = id_bytes.iter().position(|&b| b == 0).unwrap_or(20);
    if id_bytes[end..].iter().any(|&b| b != 0) {
        return Err(Failure::Invalid);
    }
    let id = core::str::from_utf8(&id_bytes[..end])
        .ok()
        .and_then(crate::apps::UserAppId::parse)
        .ok_or(Failure::Invalid)?;
    let version = u64::from_le_bytes(bytes[28..36].try_into().unwrap());
    let permissions = u16::from_le_bytes(bytes[36..38].try_into().unwrap());
    let services = u16::from_le_bytes(bytes[38..40].try_into().unwrap());
    let signer: [u8; 32] = bytes[40..72].try_into().unwrap();
    let len = u32::from_le_bytes(bytes[72..76].try_into().unwrap()) as usize;
    if version == 0
        || permissions & !0xff != 0
        || len == 0
        || len > MAX_MODULE_BYTES
        || HEADER.checked_add(len) != Some(bytes.len())
    {
        return Err(Failure::Invalid);
    }
    let key = VerifyingKey::from_bytes(&signer).map_err(|_| Failure::Invalid)?;
    let signature = Signature::from_bytes(bytes[PREFIX..HEADER].try_into().unwrap());
    let mut message = Vec::with_capacity(PREFIX + len);
    message.extend_from_slice(&bytes[..PREFIX]);
    message.extend_from_slice(&bytes[HEADER..]);
    key.verify_strict(&message, &signature)
        .map_err(|_| Failure::Invalid)?;
    Ok(Some(Signed {
        id,
        version,
        permissions,
        services,
        signer,
        image: &bytes[HEADER..],
    }))
}

/// Sign a module or gzip-encoded module using a 32-byte Ed25519 seed.
pub fn sign(
    id: crate::apps::UserAppId,
    version: u64,
    permissions: u16,
    services: u16,
    image: &[u8],
    seed: &[u8; 32],
) -> Result<Vec<u8>, Failure> {
    use ed25519_dalek::{Signer, SigningKey};
    if version == 0 || permissions & !0xff != 0 {
        return Err(Failure::Invalid);
    }
    decode(image)?;
    let key = SigningKey::from_bytes(seed);
    let mut prefix = [0u8; PREFIX];
    prefix[..8].copy_from_slice(MAGIC);
    prefix[8..8 + id.as_str().len()].copy_from_slice(id.as_str().as_bytes());
    prefix[28..36].copy_from_slice(&version.to_le_bytes());
    prefix[36..38].copy_from_slice(&permissions.to_le_bytes());
    prefix[38..40].copy_from_slice(&services.to_le_bytes());
    prefix[40..72].copy_from_slice(key.verifying_key().as_bytes());
    prefix[72..76].copy_from_slice(&(image.len() as u32).to_le_bytes());
    let mut message = Vec::with_capacity(PREFIX + image.len());
    message.extend_from_slice(&prefix);
    message.extend_from_slice(image);
    let signature = key.sign(&message);
    let mut result = Vec::with_capacity(HEADER + image.len());
    result.extend_from_slice(&prefix);
    result.extend_from_slice(&signature.to_bytes());
    result.extend_from_slice(image);
    Ok(result)
}

/// Derive an opaque grant identity from the installation nonce and signer.
pub fn identity(
    id: crate::apps::UserAppId,
    nonce: &[u8; 32],
    signer: Option<&[u8; 32]>,
) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(b"mintley-install-identity-v1\0");
    hash.update(id.as_str().as_bytes());
    hash.update(nonce);
    if let Some(key) = signer {
        hash.update(key);
    }
    hash.finalize().into()
}
