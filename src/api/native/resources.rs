//! A point-in-time measurement of usable memory and mounted storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capacity {
    pub free: u64,
    pub total: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Resources {
    pub ram: Capacity,
    pub psram: Capacity,
    pub storage: Capacity,
}
