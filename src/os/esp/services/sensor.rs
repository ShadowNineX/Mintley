//! Bounded app access to a user-selected, already connected BLE peripheral.
use mintley::api::request::Status;

/// Restricted view of the radio lifecycle for the host's main task. The
/// worker only receives a read request after the link has settled.
pub(crate) trait Link {
    /// Waiting for an existing operation. Does not start radio activity.
    fn busy(&self) -> bool;

    /// Called only after checking the installation and the exact peer grant.
    /// Return true while reestablishing a link released for standby.
    fn restoring(&mut self, peer: [u8; 6]) -> bool;
}

/// Read one raw ATT characteristic value handle (not a UUID). `peer` is the
/// six-byte address shown in the device list, most significant byte first.
/// This never powers on Bluetooth, scans, or connects on the app's behalf.
pub(crate) fn read(peer: [u8; 6], handle: u16) -> Result<Vec<u8>, Status> {
    crate::drivers::ble::read_connected(peer, handle)
}
