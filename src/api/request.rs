//! Bounded request and response values exchanged between an app and Mintley.

pub type Operation = crate::Permission;
pub const MAX_PAYLOAD_BYTES: usize = 256;

/// The result of a completed service request. Pending is represented separately.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(i32)]
pub enum Status {
    Success = 0,
    Denied = -1,
    Unsupported = -2,
    Invalid = -3,
    Failed = -4,
    Capacity = -5,
    Cancelled = -6,
}

impl Status {
    pub const fn from_code(code: i32) -> Option<Self> {
        match code {
            0 => Some(Self::Success),
            -1 => Some(Self::Denied),
            -2 => Some(Self::Unsupported),
            -3 => Some(Self::Invalid),
            -4 => Some(Self::Failed),
            -5 => Some(Self::Capacity),
            -6 => Some(Self::Cancelled),
            _ => None,
        }
    }
}

/// A request owns its payload; the host never retains a guest pointer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Request {
    pub id: u32,
    pub operation: Operation,
    len: usize,
    bytes: [u8; MAX_PAYLOAD_BYTES],
}

impl Request {
    pub fn new(id: u32, operation: Operation, payload: &[u8]) -> Option<Self> {
        if id == 0 || payload.len() > MAX_PAYLOAD_BYTES {
            return None;
        }
        let mut bytes = [0; MAX_PAYLOAD_BYTES];
        bytes[..payload.len()].copy_from_slice(payload);
        Some(Self {
            id,
            operation,
            len: payload.len(),
            bytes,
        })
    }
    /// Returns the request bytes, valid for the lifetime of this value.
    pub fn payload(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Response {
    pub id: u32,
    pub status: Status,
    len: usize,
    bytes: [u8; MAX_PAYLOAD_BYTES],
}

impl Response {
    pub fn new(id: u32, status: Status, payload: &[u8]) -> Option<Self> {
        if id == 0 || payload.len() > MAX_PAYLOAD_BYTES {
            return None;
        }
        let mut bytes = [0; MAX_PAYLOAD_BYTES];
        bytes[..payload.len()].copy_from_slice(payload);
        Some(Self {
            id,
            status,
            len: payload.len(),
            bytes,
        })
    }
    /// Returns the response bytes, valid for the lifetime of this value.
    pub fn payload(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
}
