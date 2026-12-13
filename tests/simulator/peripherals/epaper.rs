use super::*;

const FIRST: [u32; 9] = [WHITE, 0, WHITE, WHITE, WHITE, WHITE, WHITE, WHITE, 0x222222];
const PARTIAL: Duration = Duration::from_millis(32 * 4);
const SLOW: Duration = Duration::from_millis(32 * (32 + 11));
const FAST: Duration = Duration::from_millis(32 * (16 + 11));

fn settled() -> (VirtualPanel, Instant) {
    let mut panel = VirtualPanel::with_screen_size(&FIRST, 8);
    let start = Instant::now();
    panel.update(start, &FIRST, true);
    panel.update(start + SLOW, &FIRST, false);
    assert_eq!(panel.pixels(), &FIRST);
    (panel, start + SLOW)
}

#[test]
fn preview_moves_only_changed_bits_then_cleans_once() {
    let (mut panel, start) = settled();
    let mut next = FIRST;
    next[0] = 0xee_ee_ee;
    next[1] = 0x11_11_11;
    panel.preview(true);
    assert!(!panel.update(start, &next, true));
    assert!(panel.update(start + PARTIAL, &next, false));
    assert_eq!(panel.pixels()[0], 0);
    // Both old and new values quantize to black. Retain the old physical ink.
    assert_eq!(panel.pixels()[1], 0);
    panel.preview(false);
    let end = start + Duration::from_secs(5);
    assert!(panel.update(end, &next, false));
    panel.update(end + SLOW, &next, false);
    assert_eq!(panel.pixels(), &next);
    assert!(!panel.update(end + SLOW * 2, &next, true));
    assert!(panel.active.is_none());
}

#[test]
fn first_refresh_cleans_twice_without_flashing_the_touchbar() {
    let mut panel = VirtualPanel::with_screen_size(&FIRST, 8);
    let start = Instant::now();
    for (phase, ink) in [0, WHITE, 0, WHITE].into_iter().enumerate() {
        let now = start + PASS * (phase as u32 * CLEAR_PASSES);
        assert!(panel.update(now, &FIRST, phase == 0));
        assert_eq!(&panel.pixels()[..8], &[ink; 8]);
        assert_eq!(panel.pixels()[8], FIRST[8]);
    }
    assert!(panel.update(start + SLOW, &FIRST, false));
    assert_eq!(panel.pixels(), &FIRST);
    let mut changed = FIRST;
    changed[0] = 0x777777;
    panel.require_full_refresh();
    panel.update(start + SLOW, &changed, true);
    panel.update(start + SLOW + FAST, &changed, false);
    assert_eq!(panel.pixels(), &changed);
}

#[test]
fn in_flight_navigation_coalesces_to_latest_render() {
    let (mut panel, start) = settled();
    panel.preview(true);
    let mut next = FIRST;
    next[1] = WHITE;
    assert!(!panel.update(start, &next, true));
    let mut latest = next;
    latest[3] = 0;
    assert!(!panel.update(start + PARTIAL / 2, &latest, true));
    assert!(panel.update(start + PARTIAL, &latest, false));
    assert_eq!(panel.pixels(), &next);
    assert!(!panel.update(start + PARTIAL, &latest, false));
    assert!(panel.update(start + PARTIAL * 2, &latest, false));
    assert_eq!(panel.pixels(), &latest);
    assert!(!panel.update(start + PARTIAL * 3, &latest, true));
}

#[test]
fn status_only_uses_the_x_mask_without_an_idle_flash() {
    let mut frame = vec![WHITE; FRAME_PIXELS];
    let mut panel = VirtualPanel::new(&frame);
    let start = Instant::now();
    panel.update(start, &frame, true);
    panel.update(start + SLOW, &frame, false);
    frame[0] = 0;
    panel.update(start + SLOW, &frame, true);
    assert!(panel.update(start + SLOW + PARTIAL, &frame, false));
    assert_eq!(panel.pixels(), &frame);
    assert!(!panel.update(start + SLOW * 3, &frame, false));
    assert!(panel.active.is_none());
}
