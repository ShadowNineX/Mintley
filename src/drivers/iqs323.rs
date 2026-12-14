//! Decode the TRMNL X IQS323 register snapshot before classifying gestures.

#[path = "iqs323/stream.rs"]
mod stream;
pub use stream::TouchStream;

use crate::os::touch::{CHORD_JOIN_MS, Chord, Contact};

/// System Status, Gesture Status, and Slider Position, read together from 0x10.
pub const SNAPSHOT_LEN: usize = 6;
const SLIDER_MAX: u32 = 2048;
pub const SLIDER_WIDTH: u32 = SLIDER_MAX + 1;
const CHORD_SETTLE_MS: u64 = 32;
pub const STATUS_ATI_ACTIVE: u8 = 1 << 5;
pub const STATUS_ATI_ERROR: u8 = 1 << 6;
pub const STATUS_RESET: u8 = 1 << 7;
pub const STATUS_UNRELIABLE: u8 = STATUS_RESET | STATUS_ATI_ERROR | STATUS_ATI_ACTIVE;

/// Touch flags alternate with proximity in the high byte of System Status.
pub fn touch_mask(channels: u8) -> u8 {
    ((channels & 0x02) >> 1) | ((channels & 0x08) >> 2) | ((channels & 0x20) >> 3)
}

struct Touch {
    started_at: u64,
    origin: u32,
    moved: bool,
    candidate: Option<(Chord, u64, u32)>,
    chord: bool,
}

#[derive(Default)]
pub struct Iqs323 {
    touch: Option<Touch>,
}

impl Iqs323 {
    /// Convert one register snapshot into the OS touch input format.
    pub fn contact(&mut self, now_ms: u64, snapshot: [u8; SNAPSHOT_LEN]) -> Contact {
        if snapshot[0] & STATUS_UNRELIABLE != 0 {
            self.touch = None;
            return Contact::Cancel;
        }
        self.contact_at(now_ms, snapshot)
    }

    fn contact_at(
        &mut self,
        now_ms: u64,
        [_, channels, _, _, low, high]: [u8; SNAPSHOT_LEN],
    ) -> Contact {
        let mask = touch_mask(channels);
        if mask == 0 {
            self.touch = None;
            return Contact::Up;
        }
        let position = u32::from(u16::from_le_bytes([low, high]));
        let position = if position <= SLIDER_MAX {
            position
        } else {
            // A channel still provides a tap position when the slider has no coordinate.
            (2 * mask.trailing_zeros() + 1) * SLIDER_WIDTH / 6
        };
        let touch = self.touch.get_or_insert(Touch {
            started_at: now_ms,
            origin: position,
            moved: false,
            candidate: None,
            chord: false,
        });
        let chord = Chord::from_mask(mask);
        if touch.chord {
            return chord.map_or(Contact::At(position), Contact::Chord);
        }
        if let Some(chord) = chord
            && !touch.moved
        {
            let (_, since, anchor) = match touch.candidate {
                Some(candidate) if candidate.0 == chord => candidate,
                _ if now_ms.saturating_sub(touch.started_at) <= CHORD_JOIN_MS => {
                    let candidate = (chord, now_ms, position);
                    touch.candidate = Some(candidate);
                    candidate
                }
                _ => return Contact::At(position),
            };
            if anchor.abs_diff(position) >= SLIDER_WIDTH / 16 {
                touch.moved = true;
            } else if now_ms.saturating_sub(since) >= CHORD_SETTLE_MS {
                touch.chord = true;
                return Contact::Chord(chord);
            }
        } else {
            touch.candidate = None;
            touch.moved |= position.abs_diff(touch.origin) >= SLIDER_WIDTH / 8;
        }
        Contact::At(position)
    }
}

#[cfg(test)]
#[path = "../../tests/drivers/iqs323.rs"]
mod tests;
