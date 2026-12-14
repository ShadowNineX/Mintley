use alloc::{borrow::ToOwned, string::String, vec::Vec};

#[derive(Clone, Copy)]
pub enum Format {
    Bytes,
    Byte,
    Number,
}

/// Keep fields in a single record when they must be restored together.
pub trait Record: Sized {
    const FORMAT: Format = Format::Bytes;
    const MAX_BYTES: usize;
    fn encode(&self, output: &mut Vec<u8>);
    fn decode(bytes: &[u8]) -> Option<Self>;
}

impl<const N: usize> Record for [u8; N] {
    const MAX_BYTES: usize = N;
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(self);
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok()
    }
}

impl Record for String {
    const MAX_BYTES: usize = 512;
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(self.as_bytes());
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        Some(core::str::from_utf8(bytes).ok()?.to_owned())
    }
}

impl Record for bool {
    const FORMAT: Format = Format::Byte;
    const MAX_BYTES: usize = 1;
    fn encode(&self, output: &mut Vec<u8>) {
        output.push(u8::from(*self));
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0] => Some(false),
            [1] => Some(true),
            _ => None,
        }
    }
}

impl Record for u8 {
    const FORMAT: Format = Format::Byte;
    const MAX_BYTES: usize = 1;
    fn encode(&self, output: &mut Vec<u8>) {
        output.push(*self);
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        let [value] = bytes else { return None };
        Some(*value)
    }
}

impl Record for u32 {
    const FORMAT: Format = Format::Number;
    const MAX_BYTES: usize = 4;
    fn encode(&self, output: &mut Vec<u8>) {
        output.extend_from_slice(&self.to_le_bytes());
    }
    fn decode(bytes: &[u8]) -> Option<Self> {
        Some(Self::from_le_bytes(bytes.try_into().ok()?))
    }
}
