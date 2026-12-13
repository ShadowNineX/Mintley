use std::time::{Duration, Instant};

use mintley_drivers::display::{HEIGHT, Refresh, RefreshPolicy, WIDTH};

use super::preview::FRAME_HEIGHT;

const SCREEN_PIXELS: usize = (WIDTH * HEIGHT) as usize;
const FRAME_PIXELS: usize = (WIDTH * FRAME_HEIGHT) as usize;
const WHITE: u32 = 0x00ff_ffff;

// Preview approximations. The pinned FastEPD driver describes about 32 ms per
// partial pass, with four passes by default. Full waveforms vary by panel.
const PARTIAL_TIME: Duration = Duration::from_millis(128);
const INVERT_TIME: Duration = Duration::from_millis(140);
const CLEAR_TIME: Duration = Duration::from_millis(190);

#[derive(Clone, Copy)]
enum Update {
    Partial(Instant),
    Inverted(Instant),
    Cleared(Instant),
}

pub struct VirtualPanel {
    presented: Vec<u32>,
    pending: Vec<u32>,
    refresh: RefreshPolicy,
    active: Option<Update>,
    render_pending: bool,
    scene_changed: bool,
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
            refresh: RefreshPolicy::default(),
            active: None,
            render_pending: false,
            scene_changed: false,
        }
    }

    /// Ask for a full waveform if the next rendered scene changes screen pixels.
    pub fn require_full_refresh(&mut self) {
        self.scene_changed = true;
    }

    pub fn pixels(&self) -> &[u32] {
        &self.presented
    }

    /// Keep a refresh in flight and use the most recent render when it finishes.
    pub fn update(&mut self, now: Instant, desired: &[u32], rendered: bool) -> bool {
        assert_eq!(desired.len(), self.presented.len());
        let (screen, bar) = self.presented.split_at_mut(self.pending.len());
        let (desired_screen, desired_bar) = desired.split_at(self.pending.len());
        self.render_pending |= rendered;
        let bar_changed = rendered && replace_if_changed(bar, desired_bar);

        if let Some(active) = self.active {
            let screen_changed = match active {
                Update::Partial(at) | Update::Cleared(at) if now >= at => {
                    self.active = None;
                    replace_if_changed(screen, &self.pending)
                }
                Update::Inverted(at) if now >= at => {
                    self.active = Some(Update::Cleared(now + CLEAR_TIME));
                    let changed = screen.iter().any(|&pixel| pixel != WHITE);
                    if changed {
                        screen.fill(WHITE);
                    }
                    changed
                }
                _ => false,
            };
            return bar_changed || screen_changed;
        }

        if !std::mem::take(&mut self.render_pending) {
            return bar_changed;
        }
        let changed = screen
            .iter()
            .zip(desired_screen)
            .filter(|(current, desired)| current != desired)
            .count();
        let scene_changed = std::mem::take(&mut self.scene_changed);
        let Some(refresh) = self.refresh.next(changed, screen.len(), scene_changed) else {
            return bar_changed;
        };
        self.pending.copy_from_slice(desired_screen);
        let screen_changed = match refresh {
            Refresh::Partial => {
                self.active = Some(Update::Partial(now + PARTIAL_TIME));
                false
            }
            Refresh::Full => {
                self.active = Some(Update::Inverted(now + INVERT_TIME));
                let mut changed = false;
                for (pixel, &desired) in screen.iter_mut().zip(&self.pending) {
                    let inverted = desired ^ WHITE;
                    changed |= *pixel != inverted;
                    *pixel = inverted;
                }
                changed
            }
        };
        bar_changed || screen_changed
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
mod tests {
    use super::*;

    const INITIAL: [u32; 9] = [0; 9];
    const FIRST: [u32; 9] = [WHITE, 0, WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, 0];

    #[test]
    fn full_refresh_inverts_clears_and_settles_without_touchbar_flash() {
        let mut panel = VirtualPanel::with_screen_size(&INITIAL, 8);
        let start = Instant::now();
        assert!(panel.update(start, &FIRST, true));
        assert_eq!(panel.pixels(), &[0, WHITE, 0, 0, 0, 0, 0, 0, 0]);
        assert!(!panel.update(start + INVERT_TIME / 2, &FIRST, false));
        assert!(panel.update(start + INVERT_TIME, &FIRST, false));
        assert_eq!(&panel.pixels()[..8], &[WHITE; 8]);
        assert_eq!(panel.pixels()[8], INITIAL[8]);
        assert!(!panel.update(start + INVERT_TIME + CLEAR_TIME / 2, &FIRST, false));
        assert!(panel.update(start + INVERT_TIME + CLEAR_TIME, &FIRST, false));
        assert_eq!(panel.pixels(), &FIRST);
    }

    #[test]
    fn partials_hold_the_previous_pixels_and_coalesce_new_renders() {
        let mut panel = VirtualPanel::with_screen_size(&INITIAL, 8);
        let start = Instant::now();
        panel.update(start, &FIRST, true);
        panel.update(start + INVERT_TIME, &FIRST, false);
        let settled_at = start + INVERT_TIME + CLEAR_TIME;
        panel.update(settled_at, &FIRST, false);

        panel.require_full_refresh();
        assert!(!panel.update(settled_at, &FIRST, true));
        let mut next = FIRST;
        next[1] = 0x55_55_55;
        assert!(!panel.update(settled_at, &next, true));
        assert_eq!(panel.pixels(), &FIRST);

        let mut latest = next;
        latest[1] = 0xaa_aa_aa;
        assert!(!panel.update(settled_at + PARTIAL_TIME / 2, &latest, true));
        let next_at = settled_at + PARTIAL_TIME;
        assert!(panel.update(next_at, &latest, false));
        assert_eq!(panel.pixels(), &next);
        assert!(!panel.update(next_at, &latest, false));
        assert!(panel.update(next_at + PARTIAL_TIME, &latest, false));
        assert_eq!(panel.pixels(), &latest);
        assert!(!panel.update(next_at + PARTIAL_TIME, &latest, true));
    }
}
