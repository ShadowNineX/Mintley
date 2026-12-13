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
