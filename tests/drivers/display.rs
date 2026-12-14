use super::*;

#[test]
fn each_changed_slide_gets_one_immediate_clean_including_the_first_row() {
    let mut policy = RefreshPolicy::default();
    let last = vec![0x88; gray4::FRAME_BYTES];
    let mut next = last.clone();
    let windowed = FrameUpdate::Image { fullscreen: false };
    let fullscreen = FrameUpdate::Image { fullscreen: true };
    next[0] = 0x87;
    assert_eq!(
        policy.next(&last, &next, windowed, true),
        Some(Refresh::Partial)
    );
    assert_eq!(
        policy.next(&last, &next, fullscreen, true),
        Some(Refresh::SlowClear)
    );
    for hint in [windowed, fullscreen] {
        for preview in [true, false] {
            next[gray4::ROW_BYTES * 300] = 0x78;
            assert_eq!(
                policy.next(&last, &next, hint, preview),
                Some(Refresh::SlowClear)
            );
            assert_eq!(policy.next(&next, &next, hint, preview), None);
            assert_eq!(policy.settle(), None);
        }
    }
}

#[test]
fn marker_moves_do_not_flash_and_coincident_widget_edits_stay_partial() {
    let mut policy = RefreshPolicy::default();
    let mut left = vec![255; gray4::FRAME_BYTES];
    let mut right = left.clone();
    let offset = gray4::ROW_BYTES * 300;
    left[offset..offset + 210].fill(0);
    right[offset + 2000..offset + 2210].fill(0);
    policy.next(&[], &left, FrameUpdate::Clean, false);
    for i in 0..128 {
        assert_eq!(
            policy.next(&left, &right, FrameUpdate::Marker, i % 2 == 0),
            Some(Refresh::Marker(MarkerErase::default()))
        );
        assert_eq!(policy.settle(), None);
        std::mem::swap(&mut left, &mut right);
    }
    // A concurrent grayscale edit can use the live-reading waveform.
    right[offset + 3000] = 0x7f;
    assert_eq!(
        policy.next(&left, &right, FrameUpdate::Marker, true),
        Some(Refresh::StrongPartial)
    );
    right.fill(0);
    assert_eq!(
        policy.next(&left, &right, FrameUpdate::Marker, true),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.settle(), None);
}

#[test]
fn erase_adjustment_is_bounded_and_only_applies_to_marker_updates() {
    let mut policy = RefreshPolicy::default();
    let mut left = vec![255; gray4::FRAME_BYTES];
    let mut right = left.clone();
    left[gray4::ROW_BYTES * 300] = 0x0f;
    right[gray4::ROW_BYTES * 300] = 0xf0;
    assert_eq!(
        Refresh::Marker(MarkerErase::default()).partial_passes(),
        Some(8)
    );
    for n in 0..=u8::MAX {
        let Some(erase) = MarkerErase::new(n) else {
            assert!(!(3..=8).contains(&n));
            continue;
        };
        assert!((3..=8).contains(&n));
        policy.set_marker_erase(erase);
        assert_eq!(
            policy
                .next(&left, &right, FrameUpdate::Marker, false)
                .unwrap()
                .partial_passes(),
            Some(n)
        );
        assert_eq!(
            policy.next(&right, &left, FrameUpdate::Text, false),
            Some(Refresh::Partial)
        );
        assert_eq!(policy.settle(), None);
    }
}

#[test]
fn failed_transfer_discards_frame_history_but_keeps_the_arrow_setting() {
    let mut policy = RefreshPolicy::default();
    let erase = MarkerErase::new(7).unwrap();
    policy.set_marker_erase(erase);
    let mut left = vec![255; gray4::FRAME_BYTES];
    let mut right = left.clone();
    left[gray4::ROW_BYTES * 300] = 0x0f;
    right[gray4::ROW_BYTES * 300] = 0xf0;
    assert_eq!(
        policy.next(&[], &left, FrameUpdate::Clean, false),
        Some(Refresh::SlowClear)
    );
    policy.reset_history();
    assert_eq!(policy.settle(), None);
    assert_eq!(
        policy.next(&[], &right, FrameUpdate::Marker, true),
        Some(Refresh::SlowClear)
    );
    assert_eq!(
        policy.next(&right, &left, FrameUpdate::Marker, true),
        Some(Refresh::Marker(erase))
    );
}

#[test]
fn selection_reversals_settle_once_even_when_the_final_frame_matches_the_start() {
    let mut policy = RefreshPolicy::default();
    let mut a = vec![255; gray4::FRAME_BYTES];
    a[0] = 0;
    let mut b = a.clone();
    b[0] = 255;
    b[50] = 0;
    let hint = FrameUpdate::Selection;
    assert_eq!(
        policy.next(&[], &a, FrameUpdate::Clean, false),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.next(&a, &a, hint, true), None);
    assert_eq!(policy.settle(), None);
    assert_eq!(policy.next(&a, &b, hint, true), Some(Refresh::TextPartial));
    assert_eq!(policy.next(&b, &a, hint, true), Some(Refresh::TextPartial));
    assert_eq!(policy.next(&a, &a, hint, false), None);
    assert_eq!(policy.settle(), Some(Refresh::Regional));
    assert_eq!(policy.regions().spans(0).collect::<Vec<_>>(), vec![96..108]);
    assert_eq!(policy.settle(), None);
    assert_eq!(policy.next(&a, &b, hint, true), Some(Refresh::TextPartial));
    assert_eq!(
        policy.next(&b, &b, FrameUpdate::Alert, true),
        Some(Refresh::FastClear)
    );
    assert_eq!(policy.settle(), None);
}

#[test]
fn selection_cleanup_survives_live_ticks_but_not_an_intervening_full_clear() {
    let mut policy = RefreshPolicy::default();
    let mut a = vec![255; gray4::FRAME_BYTES];
    let mut b = a.clone();
    a[gray4::ROW_BYTES * 200] = 0;
    b[gray4::ROW_BYTES * 300] = 0;
    let mut tick = b.clone();
    tick[gray4::ROW_BYTES * 301] = 0x71;
    for _ in 0..30 {
        assert_eq!(
            policy.next(&a, &b, FrameUpdate::Selection, true),
            Some(Refresh::TextPartial)
        );
        assert_eq!(
            policy.next(&b, &a, FrameUpdate::Selection, true),
            Some(Refresh::TextPartial)
        );
    }
    policy.next(&a, &b, FrameUpdate::Selection, true);
    assert_eq!(
        policy.next(&b, &tick, FrameUpdate::Widgets, true),
        Some(Refresh::StrongPartial)
    );
    assert_eq!(policy.settle(), Some(Refresh::Regional));
    assert_eq!(policy.regions().spans(200).count(), 1);
    assert_eq!(policy.regions().spans(300).count(), 0);
    assert_eq!(policy.settle(), None);
    policy.next(&tick, &a, FrameUpdate::Selection, true);
    assert_eq!(
        policy.next(&a, &b, FrameUpdate::Clean, true),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.settle(), None);
    assert_eq!(
        policy.next(&b, &a, FrameUpdate::Selection, false),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.settle(), None);
}

#[test]
fn small_binary_edits_leave_gray_neighbors_alone_and_clean_periodically() {
    let mut policy = RefreshPolicy::default();
    let mut old = vec![0x7f; gray4::FRAME_BYTES];
    let mut new = old.clone();
    new[99 * gray4::ROW_BYTES] = 0x70;
    new[102 * gray4::ROW_BYTES] = 0x70;
    assert_eq!(
        policy.next(&[], &old, FrameUpdate::Scene, false),
        Some(Refresh::SlowClear)
    );
    for edit in 1..=RefreshPolicy::CLEAN_AFTER {
        assert_eq!(
            policy.next(&old, &new, FrameUpdate::Content, true),
            Some(Refresh::Partial)
        );
        let expected = (edit == RefreshPolicy::CLEAN_AFTER).then_some(Refresh::SlowClear);
        assert_eq!(policy.settle(), expected);
        assert_eq!(policy.settle(), None);
        std::mem::swap(&mut old, &mut new);
    }
}

#[test]
fn photo_edits_and_broad_replacements_still_restore_all_gray_levels() {
    let mut policy = RefreshPolicy::default();
    let white = vec![0xff; gray4::FRAME_BYTES];
    let mut edited = white.clone();
    edited[99 * gray4::ROW_BYTES] = 0x88;
    assert_eq!(
        policy.next(&white, &edited, FrameUpdate::Content, true),
        Some(Refresh::Partial)
    );
    assert_eq!(policy.settle(), Some(Refresh::SlowClear));
    edited.fill(0);
    assert_eq!(
        policy.next(&white, &edited, FrameUpdate::Content, false),
        Some(Refresh::FastClear)
    );
}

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
fn clean_erases_ghosting_immediately_even_during_preview_or_with_identical_pixels() {
    let mut policy = RefreshPolicy::default();
    let a = [255; 4];
    let b = [0; 4];
    policy.next(&[], &a, FrameUpdate::Scene, false);
    assert_eq!(
        policy.next(&a, &b, FrameUpdate::Clean, false),
        Some(Refresh::SlowClear)
    );
    assert_eq!(
        policy.next(&b, &a, FrameUpdate::Scene, true),
        Some(Refresh::Partial)
    );
    assert_eq!(
        policy.next(&a, &a, FrameUpdate::Clean, true),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.settle(), None);
    assert_eq!(policy.next(&a, &a, FrameUpdate::Content, false), None);
}

#[test]
fn erase_drives_only_vacated_status_pixels_including_light_gray_edges() {
    let mut policy = RefreshPolicy::default();
    let mut asleep = vec![0xff; gray4::FRAME_BYTES];
    asleep[0] = 0x7e; // neighbor unchanged, pale edge normally dithered to white
    asleep[1] = 0x01;
    asleep[gray4::ROW_BYTES * 68] = 0x12;
    let mut awake = asleep.clone();
    awake[0] = 0x7f;
    awake[1] = 0xff;
    let mode = policy
        .next(&asleep, &awake, FrameUpdate::EraseIndicator, false)
        .unwrap();
    assert_eq!(mode, Refresh::StrongPartial);
    assert_eq!(mode.partial_passes(), Some(8));
    let mut planes = vec![255; gray4::MASK_BYTES * 2];
    assert!(gray4::transition(&asleep, &awake, &mut planes, mode));
    let (before, after) = planes.split_at(gray4::MASK_BYTES);
    assert_eq!(before[0] ^ after[0], 0b0111_0000);
    assert_eq!(after[0] & 0b0111_0000, 0b0111_0000);
    assert_eq!(before[1..], after[1..]);
    assert_eq!(policy.settle(), None);
    assert_eq!(
        policy.next(&awake, &awake, FrameUpdate::EraseIndicator, false),
        None
    );
    assert_eq!(
        policy.next(&awake, &asleep, FrameUpdate::EraseIndicator, false),
        Some(Refresh::Partial)
    );
    awake[2] = 0xf0;
    assert_eq!(
        policy.next(&asleep, &awake, FrameUpdate::EraseIndicator, false),
        Some(Refresh::StrongPartial)
    );
    awake[2] = 0xff;
    awake[gray4::ROW_BYTES * 68] = 0xff;
    assert_ne!(
        policy.next(&asleep, &awake, FrameUpdate::EraseIndicator, false),
        Some(Refresh::StrongPartial)
    );
}

#[test]
fn a_status_tick_erases_pale_edges_even_when_the_adjacent_pixel_darkens() {
    let mut policy = RefreshPolicy::default();
    let mut old = vec![255; gray4::FRAME_BYTES];
    let mut new = old.clone();
    old[0] = 0xfe;
    new[0] = 0x0f;
    let mode = policy.next(&old, &new, FrameUpdate::Content, true).unwrap();
    assert_eq!(mode, Refresh::TextPartial);
    let mut planes = vec![0; gray4::MASK_BYTES * 2];
    assert!(gray4::transition(&old, &new, &mut planes, mode));
    assert_eq!(planes[0], 0x80);
    assert_eq!(planes[gray4::MASK_BYTES], 0x40);
    assert_eq!(policy.settle(), None);
}

#[test]
fn repeated_widget_ticks_stay_partial_and_large_changes_still_use_grayscale() {
    let mut policy = RefreshPolicy::default();
    let mut a = vec![255; gray4::FRAME_BYTES];
    let mut b = a.clone();
    b[gray4::ROW_BYTES * 180] = 0x16;
    for _ in 0..120 {
        assert_eq!(
            policy.next(&a, &b, FrameUpdate::Widgets, false),
            Some(Refresh::StrongPartial)
        );
        assert_eq!(policy.settle(), None);
        std::mem::swap(&mut a, &mut b);
    }
    b.fill(0x66);
    assert_eq!(
        policy.next(&a, &b, FrameUpdate::Widgets, false),
        Some(Refresh::SlowClear)
    );
}

#[test]
fn clock_in_the_status_strip_stays_partial_while_other_edits_await_cleanup() {
    let mut policy = RefreshPolicy::default();
    let mut old = vec![255; gray4::FRAME_BYTES];
    let mut new = old.clone();
    new[gray4::ROW_BYTES * 180] = 0;
    for _ in 0..RefreshPolicy::CLEAN_AFTER {
        assert_eq!(
            policy.next(&old, &new, FrameUpdate::Text, false),
            Some(Refresh::Partial)
        );
        std::mem::swap(&mut old, &mut new);
    }
    new.clone_from(&old);
    new[0] = 0;
    assert_eq!(
        policy.next(&old, &new, FrameUpdate::Content, false),
        Some(Refresh::Partial)
    );
    assert_eq!(
        policy.next(&new, &old, FrameUpdate::Text, false),
        Some(Refresh::TextPartial)
    );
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

#[test]
fn an_alert_always_clears_once_and_cancels_pending_cleanup() {
    let mut policy = RefreshPolicy::default();
    let old = [255; 4];
    let new = [0; 4];
    assert_eq!(
        policy.next(&old, &new, FrameUpdate::Scene, true),
        Some(Refresh::Partial)
    );
    for _ in 0..10 {
        assert_eq!(
            policy.next(&new, &new, FrameUpdate::Alert, true),
            Some(Refresh::FastClear)
        );
        assert_eq!(policy.settle(), None);
        assert_eq!(policy.next(&new, &new, FrameUpdate::Content, false), None);
    }
}

#[test]
fn small_text_edits_are_partial_and_large_replacements_clean_immediately() {
    let mut policy = RefreshPolicy::default();
    let mut white = vec![255; gray4::FRAME_BYTES];
    let mut text = white.clone();
    let start = STATUS_HEIGHT as usize * gray4::ROW_BYTES;
    let end = start + gray4::FRAME_BYTES / 24;
    text[start..end].fill(0x15);
    let mut planes = vec![0; gray4::MASK_BYTES * 2];
    let mode = policy.next(&white, &text, FrameUpdate::Text, true).unwrap();
    assert_eq!(mode, Refresh::TextPartial);
    assert_eq!(mode.partial_passes(), Some(8));
    assert!(gray4::transition(&white, &text, &mut planes, mode));
    let (before, after) = planes.split_at(gray4::MASK_BYTES);
    assert_eq!(before[start / 4], 255);
    assert_eq!(after[start / 4], 0);
    assert_eq!(policy.settle(), None);
    for edit in 2..=RefreshPolicy::CLEAN_AFTER {
        std::mem::swap(&mut white, &mut text);
        assert_eq!(
            policy.next(&white, &text, FrameUpdate::Text, false),
            Some(mode)
        );
        assert_eq!(
            policy.settle(),
            (edit == RefreshPolicy::CLEAN_AFTER).then_some(Refresh::SlowClear)
        );
    }
    // One extra changed pixel exceeds the edit budget, even in preview.
    let all_white = vec![255; gray4::FRAME_BYTES];
    let mut broad = all_white.clone();
    broad[start..end].fill(0x11);
    broad[end] = 0x1f;
    assert_eq!(
        policy.next(&all_white, &broad, FrameUpdate::Text, true),
        Some(Refresh::SlowClear)
    );
    assert_eq!(policy.settle(), None);
    assert_eq!(
        policy.next(&all_white, &text, FrameUpdate::Clean, true),
        Some(Refresh::SlowClear)
    );
}
