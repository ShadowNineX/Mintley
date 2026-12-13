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
