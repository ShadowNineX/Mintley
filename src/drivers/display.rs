//! Native landscape dimensions and refresh policy of the TRMNL X panel.

pub mod gray4;

pub const WIDTH: u32 = 1872;
pub const HEIGHT: u32 = 1404;
pub const STATUS_HEIGHT: u32 = 68;

/// Presentation hint from the OS compositor. The driver owns the refresh timing.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum FrameUpdate {
    Unchanged,
    Content,
    Scene,
}

/// A panel backend lends a draw target to the OS and applies the completed frame.
pub trait DisplayDriver {
    type Target;
    type Error;

    fn target(&mut self) -> &mut Self::Target;
    fn present(&mut self, update: FrameUpdate) -> Result<bool, Self::Error>;
}

pub const PARTIAL_PASSES: u8 = 3;
pub const GRAY_PASSES: u8 = 9;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refresh {
    Partial,
    FastClear,
    SlowClear,
}

/// Shared by FastEPD and the desktop panel. Only submit completed Gray4
/// frames. A status tick never schedules a cleanup on its own.
#[derive(Default)]
pub struct RefreshPolicy {
    full_count: u8,
    needs_quality: bool,
}

impl RefreshPolicy {
    pub fn next(
        &mut self,
        last: &[u8],
        next: &[u8],
        update: FrameUpdate,
        preview: bool,
    ) -> Option<Refresh> {
        if update == FrameUpdate::Unchanged || last == next {
            return None;
        }
        if !last.is_empty() && preview {
            self.needs_quality = true;
            return Some(Refresh::Partial);
        }
        if !self.needs_quality && update == FrameUpdate::Content && gray4::status_only(last, next) {
            return Some(Refresh::Partial);
        }
        Some(self.full())
    }

    pub fn settle(&mut self) -> Option<Refresh> {
        self.needs_quality.then(|| self.full())
    }

    fn full(&mut self) -> Refresh {
        let slow = self.needs_quality || self.full_count.is_multiple_of(8);
        self.needs_quality = false;
        self.full_count = self.full_count.wrapping_add(1);
        if slow {
            Refresh::SlowClear
        } else {
            Refresh::FastClear
        }
    }
}

#[cfg(test)]
#[path = "../../tests/drivers/display.rs"]
mod tests;
