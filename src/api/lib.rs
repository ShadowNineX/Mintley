//! Allocation-free app ABI and requests. Native app contracts opt into `alloc`.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(feature = "native")]
extern crate alloc;

pub mod abi;
#[cfg(feature = "native")]
pub mod native;
pub mod request;

/// Discriminants are the bit positions in a signed package manifest.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[repr(u8)]
pub enum Permission {
    Internet = 0,
    LocalNetwork,
    Notifications,
    SharedStorage,
    Bluetooth,
    DeviceInformation,
    BackgroundExecution,
    PreventSleep,
}

impl Permission {
    pub const ALL: [Self; 8] = [
        Self::Internet,
        Self::LocalNetwork,
        Self::Notifications,
        Self::SharedStorage,
        Self::Bluetooth,
        Self::DeviceInformation,
        Self::BackgroundExecution,
        Self::PreventSleep,
    ];

    pub const fn bit(self) -> u16 {
        1 << self as u8
    }
}

impl TryFrom<u8> for Permission {
    type Error = ();

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        Self::ALL.get(usize::from(value)).copied().ok_or(())
    }
}
