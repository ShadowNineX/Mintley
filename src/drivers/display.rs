//! Native landscape dimensions and refresh policy of the TRMNL X panel.

pub mod gray4;
mod regions;
pub use regions::Regions;
pub mod scan;

pub const WIDTH: u32 = 1872;
pub const HEIGHT: u32 = 1404;
pub const STATUS_HEIGHT: u32 = 68;

/// Presentation hint from the OS compositor. The driver owns the refresh timing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameUpdate {
    Unchanged,
    Content,
    /// An edit within the same text layout, without images.
    Text,
    /// A compact black marker moved on white within the same page.
    Marker,
    /// A large highlight moved on the same page. Clean once after the last move.
    Selection,
    /// A composed playlist or app image. A fullscreen image owns the top rows too.
    Image {
        fullscreen: bool,
    },
    Scene,
    /// One fast clear per Clock request, even if the pixels are unchanged.
    Alert,
    /// A retained image needs the full black/white erase before grayscale.
    Clean,
    /// Remove an indicator from the otherwise unchanged white status bar.
    EraseIndicator,
    /// Only live readings in the current widget layout have changed.
    Widgets,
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

/// Total white passes on a vacated arrow. Never exceed a stock white clear.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MarkerErase(u8);

impl MarkerErase {
    pub fn new(passes: u8) -> Option<Self> {
        (PARTIAL_PASSES..=8)
            .contains(&passes)
            .then_some(Self(passes))
    }
}

impl Default for MarkerErase {
    fn default() -> Self {
        Self(8)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Refresh {
    Partial,
    Marker(MarkerErase),
    StrongPartial,
    TextPartial,
    /// A complete calibrated refresh confined to the vacated widgets.
    Regional,
    FastClear,
    SlowClear,
}

impl Refresh {
    pub fn partial_passes(self) -> Option<u8> {
        match self {
            Self::Partial => Some(PARTIAL_PASSES),
            Self::Marker(erase) => Some(erase.0),
            // Match the eight passes of the stock black and white clears,
            // but drive only the pixels changing on this update.
            Self::StrongPartial | Self::TextPartial => Some(8),
            Self::Regional | Self::FastClear | Self::SlowClear => None,
        }
    }
}

/// Shared by the Rust X driver and the desktop panel. Only submit completed Gray4
/// frames. A status tick never schedules a cleanup on its own.
#[derive(Default)]
pub struct RefreshPolicy {
    marker_erase: MarkerErase,
    full_count: u8,
    ink_edits: u8,
    selection_pending: bool,
    regions: Regions,
    needs_quality: bool,
}

impl RefreshPolicy {
    pub fn set_marker_erase(&mut self, erase: MarkerErase) {
        self.marker_erase = erase;
    }

    /// Discard frame history after a failed transfer. Keep the erase setting
    /// for the rest of this boot so retries use the same calibration.
    pub fn reset_history(&mut self) {
        *self = Self {
            marker_erase: self.marker_erase,
            ..Self::default()
        };
    }

    // Conservative initial limit for repeated edits in the same area.
    const CLEAN_AFTER: u8 = 24;

    pub fn next(
        &mut self,
        last: &[u8],
        next: &[u8],
        update: FrameUpdate,
        preview: bool,
    ) -> Option<Refresh> {
        if update == FrameUpdate::Alert {
            self.full();
            return Some(Refresh::FastClear);
        }
        if update == FrameUpdate::Clean {
            // Even a byte-identical frame can still have physical ghosting.
            self.needs_quality = true;
            return Some(self.full());
        }
        if update == FrameUpdate::Unchanged || last == next {
            return None;
        }
        let update = match update {
            // Only a small binary cursor move can use extra white passes.
            // A coincident grayscale edit uses the live-reading waveform.
            FrameUpdate::Marker if !self.needs_quality && gray4::marker_change(last, next) => {
                return Some(Refresh::Marker(self.marker_erase));
            }
            FrameUpdate::Marker => FrameUpdate::Widgets,
            // A slide can change by as little as a single number. Always restore
            // all gray levels before displaying the next image, even during taps.
            // Windowed players can also report the same slide with a new clock.
            FrameUpdate::Image { fullscreen: false } if gray4::status_only(last, next) => {
                FrameUpdate::Content
            }
            FrameUpdate::Image { .. } => {
                self.needs_quality = true;
                return Some(self.full());
            }
            other => other,
        };
        if update == FrameUpdate::Selection {
            // Keep vacated keys separate, even when moving diagonally.
            if preview && gray4::small_edit(last, next) {
                if !self.selection_pending {
                    self.regions.clear();
                }
                self.regions.record(last, next);
                self.selection_pending = !self.regions.is_empty();
                return Some(Refresh::TextPartial);
            }
            self.needs_quality = true;
            return Some(self.full());
        }
        let accepts_partial = matches!(
            update,
            FrameUpdate::Content
                | FrameUpdate::Text
                | FrameUpdate::EraseIndicator
                | FrameUpdate::Widgets
        );
        if accepts_partial && gray4::status_only(last, next) {
            // A clock tick can update the strip while the driver still
            // owes a quality pass for a previous edit elsewhere.
            if gray4::lightens_status(last, next) {
                return Some(if update == FrameUpdate::EraseIndicator {
                    Refresh::StrongPartial
                } else {
                    Refresh::TextPartial
                });
            }
            return Some(Refresh::Partial);
        }
        if accepts_partial && !self.needs_quality {
            if update == FrameUpdate::Widgets && gray4::small_edit(last, next) {
                return Some(Refresh::StrongPartial);
            }
            let edit = if gray4::small_ink_change(last, next) {
                Some(Refresh::Partial)
            } else if update == FrameUpdate::Text && gray4::small_edit(last, next) {
                Some(Refresh::TextPartial)
            } else {
                None
            };
            if edit.is_some() {
                self.ink_edits += 1;
                self.needs_quality = self.ink_edits >= Self::CLEAN_AFTER;
                return edit;
            }
        }
        // A broad replacement or exhausted edit budget needs a clean base
        // now. A preview followed by a delayed flash would leave stale ink
        // under the next edit, particularly while a live timer is running.
        if matches!(update, FrameUpdate::Text | FrameUpdate::Widgets) {
            self.needs_quality = true;
            return Some(self.full());
        }
        if !last.is_empty() && preview {
            self.needs_quality = true;
            return Some(Refresh::Partial);
        }
        Some(self.full())
    }

    pub fn settle(&mut self) -> Option<Refresh> {
        // A pending selection does not force intervening status or live
        // widget ticks to flash. A scene change consumes the cleanup early.
        if self.needs_quality {
            Some(self.full())
        } else {
            std::mem::take(&mut self.selection_pending).then_some(Refresh::Regional)
        }
    }

    pub fn regions(&self) -> &Regions {
        &self.regions
    }

    fn full(&mut self) -> Refresh {
        let slow =
            self.needs_quality || self.selection_pending || self.full_count.is_multiple_of(8);
        self.ink_edits = 0;
        self.selection_pending = false;
        self.regions.clear();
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
