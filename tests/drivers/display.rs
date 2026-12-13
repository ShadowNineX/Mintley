use super::*;

#[test]
fn preview_burst_needs_one_slow_clean_and_no_duplicate_transfer() {
    let mut policy = RefreshPolicy::default();
    let a = [255; 4];
    let b = [0; 4];
    assert_eq!(
        policy.next(&[], &a, FrameUpdate::Scene, true),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.next(&a, &a, FrameUpdate::Scene, true), None);
    assert_eq!(policy.settle(), None);
    for _ in 0..15 {
        assert_eq!(
            policy.next(&a, &b, FrameUpdate::Content, true),
            Some(Refresh::Partial)
        );
        assert_eq!(
            policy.next(&b, &a, FrameUpdate::Scene, true),
            Some(Refresh::Partial)
        );
    }
    assert_eq!(policy.settle(), Some(Refresh::SlowClear));
    assert_eq!(policy.settle(), None);
}

#[test]
fn minute_updates_are_differential_and_full_updates_follow_the_x_cadence() {
    let mut policy = RefreshPolicy::default();
    let a = vec![255; gray4::FRAME_BYTES];
    let mut b = a.clone();
    b[0] = 0;
    assert_eq!(
        policy.next(&[], &a, FrameUpdate::Scene, false),
        Some(Refresh::SlowClear)
    );
    assert_eq!(
        policy.next(&a, &b, FrameUpdate::Content, false),
        Some(Refresh::Partial)
    );
    assert_eq!(policy.settle(), None);
    for _ in 1..8 {
        assert_eq!(
            policy.next(&a, &b, FrameUpdate::Scene, false),
            Some(Refresh::FastClear)
        );
    }
    assert_eq!(
        policy.next(&a, &b, FrameUpdate::Scene, false),
        Some(Refresh::SlowClear)
    );
}
