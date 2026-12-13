//! Native landscape dimensions and refresh policy of the TRMNL X panel.

pub mod gray4;

pub const WIDTH: u32 = 1872;
pub const HEIGHT: u32 = 1404;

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

const MAX_PARTIALS: u8 = 8;
// Repaint the entire panel when at least one fifth of its pixels change.
const MAJOR_CHANGE_DIVISOR: usize = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refresh {
    Partial,
    Full,
}

#[derive(Default)]
pub struct RefreshPolicy {
    refreshed: bool,
    partials: u8,
}

impl RefreshPolicy {
    pub fn next(&mut self, changed: usize, total: usize, scene_changed: bool) -> Option<Refresh> {
        if changed == 0 || total == 0 {
            return None;
        }
        if !self.refreshed
            || scene_changed
            || self.partials == MAX_PARTIALS
            || changed >= total.div_ceil(MAJOR_CHANGE_DIVISOR)
        {
            self.refreshed = true;
            self.partials = 0;
            Some(Refresh::Full)
        } else {
            self.partials += 1;
            Some(Refresh::Partial)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_refresh_replaces_the_ninth_partial_update() {
        let mut policy = RefreshPolicy::default();
        assert_eq!(policy.next(0, 100, true), None);
        assert_eq!(policy.next(1, 100, false), Some(Refresh::Full));
        for _ in 0..MAX_PARTIALS {
            assert_eq!(policy.next(1, 100, false), Some(Refresh::Partial));
            assert_eq!(policy.next(0, 100, false), None);
        }
        assert_eq!(policy.next(1, 100, false), Some(Refresh::Full));
        assert_eq!(policy.next(1, 100, false), Some(Refresh::Partial));
    }

    #[test]
    fn scene_and_large_pixel_changes_refresh_the_whole_panel() {
        let mut policy = RefreshPolicy::default();
        assert_eq!(policy.next(1, 101, false), Some(Refresh::Full));
        assert_eq!(policy.next(20, 101, false), Some(Refresh::Partial));
        assert_eq!(policy.next(21, 101, false), Some(Refresh::Full));
        assert_eq!(policy.next(1, 101, true), Some(Refresh::Full));
        assert_eq!(policy.next(0, 101, true), None);
    }
}
