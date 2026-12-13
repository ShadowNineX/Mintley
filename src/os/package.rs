//! Bound encoded and decoded sizes independently and accept just one gzip member.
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
