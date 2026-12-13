use std::time::{Duration, Instant};

use mintley::drivers::display::{
    FrameUpdate, GRAY_PASSES, HEIGHT, PARTIAL_PASSES, Refresh, RefreshPolicy, WIDTH, gray4,
};

use super::preview::FRAME_HEIGHT;

const SCREEN_PIXELS: usize = (WIDTH * HEIGHT) as usize;
const FRAME_PIXELS: usize = (WIDTH * FRAME_HEIGHT) as usize;
const WHITE: u32 = 0x00ff_ffff;

// Nominal FastEPD pass duration. Model the same black/white clean sequence,
// neutral passes, 3-pass differential and 9-pass grayscale render as the X.
const PASS: Duration = Duration::from_millis(32);
const CLEAR_PASSES: u32 = 8;

struct Update {
    start: Instant,
    mode: Refresh,
    phase: Option<u32>,
}

pub struct VirtualPanel {
    presented: Vec<u32>,
    pending: Vec<u32>,
    last: Vec<u8>,
    packed: Vec<u8>,
    planes: Vec<u8>,
    refresh: RefreshPolicy,
    active: Option<Update>,
    render_pending: bool,
    scene_changed: bool,
    preview: bool,
}

impl VirtualPanel {
    pub fn new(initial: &[u32]) -> Self {
        assert_eq!(initial.len(), FRAME_PIXELS);
        Self::with_screen_size(initial, SCREEN_PIXELS)
    }

    fn with_screen_size(initial: &[u32], screen_size: usize) -> Self {
        Self {
            presented: initial.to_vec(),
            pending: vec![0; screen_size],
            last: Vec::with_capacity(screen_size / 2),
            packed: vec![0; screen_size / 2],
            planes: vec![0; screen_size / 4],
            refresh: RefreshPolicy::default(),
            active: None,
            render_pending: false,
            scene_changed: false,
            preview: false,
        }
    }

    pub fn require_full_refresh(&mut self) {
        self.scene_changed = true;
    }

    pub fn preview(&mut self, enabled: bool) {
        self.preview = enabled;
    }

    pub fn pixels(&self) -> &[u32] {
        &self.presented
    }

    pub fn update(&mut self, now: Instant, desired: &[u32], rendered: bool) -> bool {
        assert_eq!(desired.len(), self.presented.len());
        let (screen, bar) = self.presented.split_at_mut(self.pending.len());
        let (desired, desired_bar) = desired.split_at(self.pending.len());
        self.render_pending |= rendered;
        let bar_changed = rendered && replace_if_changed(bar, desired_bar);

        // A transfer already in progress finishes before the newest frame can
        // start. Use absolute deadlines so a slow desktop cannot elongate it.
        if self.active.is_none() {
            let mut mode = None;
            if std::mem::take(&mut self.render_pending) {
                for (pair, byte) in desired.as_chunks::<2>().0.iter().zip(&mut self.packed) {
                    let high = (pair[0] & 255) / 17;
                    let low = (pair[1] & 255) / 17;
                    *byte = ((high << 4) | low) as u8;
                }
                let hint = if std::mem::take(&mut self.scene_changed) {
                    FrameUpdate::Scene
                } else {
                    FrameUpdate::Content
                };
                mode = self
                    .refresh
                    .next(&self.last, &self.packed, hint, self.preview);
                if mode == Some(Refresh::Partial) {
                    if gray4::preview(&self.last, &self.packed, &mut self.planes) {
                        let (before, after) = self.planes.split_at(self.planes.len() / 2);
                        self.pending.copy_from_slice(screen);
                        for (i, (&a, &b)) in before.iter().zip(after).enumerate() {
                            if a == b {
                                continue;
                            }
                            for bit in 0..8 {
                                let mask = 0x80 >> bit;
                                if (a ^ b) & mask != 0 {
                                    self.pending[i * 8 + bit] =
                                        if b & mask == 0 { 0 } else { WHITE };
                                }
                            }
                        }
                    } else {
                        mode = None;
                    }
                }
                std::mem::swap(&mut self.last, &mut self.packed);
                self.packed.resize(screen.len() / 2, 0);
            }
            if mode.is_none() && !self.preview {
                mode = self.refresh.settle();
            }
            let Some(mode) = mode else { return bar_changed };
            if mode != Refresh::Partial {
                self.pending.copy_from_slice(desired);
            }
            self.active = Some(Update {
                start: now,
                mode,
                phase: None,
            });
        }

        let update = self.active.as_mut().unwrap();
        let passes = (now.duration_since(update.start).as_millis() / PASS.as_millis()) as u32;
        let phases = match update.mode {
            Refresh::Partial => 0,
            Refresh::FastClear => 2,
            Refresh::SlowClear => 4,
        };
        let draw = if phases == 0 {
            u32::from(PARTIAL_PASSES) + 1
        } else {
            u32::from(GRAY_PASSES) + 2
        };
        if passes >= phases * CLEAR_PASSES + draw {
            self.active = None;
            return replace_if_changed(screen, &self.pending) || bar_changed;
        }
        if phases > 0 {
            let phase = (passes / CLEAR_PASSES).min(phases - 1);
            if update.phase.replace(phase) == Some(phase) {
                return bar_changed;
            }
            let ink = if phase.is_multiple_of(2) { 0 } else { WHITE };
            if screen.iter().any(|&pixel| pixel != ink) {
                screen.fill(ink);
                return true;
            }
        }
        bar_changed
    }
}

fn replace_if_changed(pixels: &mut [u32], desired: &[u32]) -> bool {
    if pixels == desired {
        return false;
    }
    pixels.copy_from_slice(desired);
    true
}

#[cfg(test)]
#[path = "../../../tests/simulator/peripherals/epaper.rs"]
mod tests;
