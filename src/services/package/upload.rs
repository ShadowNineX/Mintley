//! A bounded RAM buffer owned by one transport session. Only a complete
//! transfer reaches the normal installer, which checks the signature and ID.
use super::MAX_PACKAGE_BYTES;
use crate::apps::{Failure, LOAD_CHUNK_BYTES, UserAppId};

struct Incoming {
    id: UserAppId,
    expected: usize,
    image: Vec<u8>,
}

#[derive(Default)]
pub struct Upload(Option<Incoming>);

impl Upload {
    pub fn active(&self) -> bool {
        self.0.is_some()
    }

    pub fn cancel(&mut self) {
        self.0 = None;
    }

    pub fn begin(&mut self, id: UserAppId, expected: usize) -> Result<(), Failure> {
        self.cancel();
        if !(1..=MAX_PACKAGE_BYTES).contains(&expected) {
            return Err(Failure::Transfer);
        }
        let mut image = Vec::new();
        image
            .try_reserve_exact(expected)
            .map_err(|_| Failure::Memory)?;
        self.0 = Some(Incoming {
            id,
            expected,
            image,
        });
        Ok(())
    }

    /// Rejecting a chunk discards the entire partial upload.
    pub fn receive(&mut self, hex: &str) -> Result<usize, Failure> {
        let mut incoming = self.0.take().ok_or(Failure::Transfer)?;
        let (pairs, remainder) = hex.as_bytes().as_chunks::<2>();
        if !remainder.is_empty()
            || !(1..=LOAD_CHUNK_BYTES).contains(&pairs.len())
            || pairs.len() > incoming.expected - incoming.image.len()
            || !hex.as_bytes().iter().all(u8::is_ascii_hexdigit)
        {
            return Err(Failure::Transfer);
        }
        for pair in pairs {
            let digits = std::str::from_utf8(pair).map_err(|_| Failure::Transfer)?;
            incoming
                .image
                .push(u8::from_str_radix(digits, 16).map_err(|_| Failure::Transfer)?);
        }
        let received = incoming.image.len();
        self.0 = Some(incoming);
        Ok(received)
    }

    pub fn finish(&mut self) -> Result<(UserAppId, Vec<u8>), Failure> {
        let incoming = self.0.take().ok_or(Failure::Transfer)?;
        if incoming.image.len() != incoming.expected {
            return Err(Failure::Transfer);
        }
        Ok((incoming.id, incoming.image))
    }
}
