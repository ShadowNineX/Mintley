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
    panel.request(FrameUpdate::Scene);
    panel.update(start + SLOW, &changed, true);
    panel.update(start + SLOW + FAST, &changed, false);
    assert_eq!(panel.pixels(), &changed);
}

#[test]
fn queued_clean_survives_a_following_content_update() {
    let (mut panel, start) = settled();
    panel.preview(true);
    let mut menu = FIRST;
    menu[1] = WHITE;
    panel.update(start, &menu, true);
    panel.request(FrameUpdate::Clean);
    panel.update(start + PARTIAL / 2, &FIRST, true);
    panel.request(FrameUpdate::Content);
    panel.update(start + PARTIAL, &FIRST, true);
    panel.update(start + PARTIAL, &FIRST, false);
    assert_eq!(panel.active.as_ref().unwrap().mode, Refresh::SlowClear);
    panel.update(start + PARTIAL + SLOW, &FIRST, false);
    assert_eq!(panel.pixels(), &FIRST);
    assert!(!panel.busy());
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
    assert!(
        panel.busy(),
        "queued confirmation has not reached the panel"
    );
    assert!(!panel.update(start + PARTIAL, &latest, false));
    assert!(panel.busy());
    assert!(panel.update(start + PARTIAL * 2, &latest, false));
    assert!(!panel.busy());
    assert_eq!(panel.pixels(), &latest);
    assert!(!panel.update(start + PARTIAL * 3, &latest, true));
}

#[test]
fn erasing_an_indicator_takes_eight_white_passes_then_neutral() {
    let mut frame = vec![WHITE; FRAME_PIXELS];
    frame[1] = 0;
    frame[2] = 0x777777;
    let mut panel = VirtualPanel::new(&frame);
    let start = Instant::now();
    panel.update(start, &frame, true);
    let ready = start + SLOW;
    panel.update(ready, &frame, false);
    frame[1] = WHITE;
    panel.request(FrameUpdate::EraseIndicator);
    panel.update(ready, &frame, true);
    assert_eq!(panel.active.as_ref().unwrap().mode, Refresh::StrongPartial);
    assert!(!panel.update(ready + PASS * 8, &frame, false));
    assert_eq!(panel.pixels()[1], 0);
    assert!(panel.update(ready + PASS * 9, &frame, false));
    assert_eq!(panel.pixels(), &frame);
    assert!(!panel.busy());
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

#[test]
fn selection_burst_cleans_once_at_idle_then_presents_queued_input() {
    fn outline(frame: &mut [u32], x: usize, y: usize, ink: u32) -> Vec<usize> {
        let mut pixels = Vec::new();
        for dy in 0..5 {
            for dx in 0..5 {
                if dx == 0 || dx == 4 || dy == 0 || dy == 4 {
                    let index = (y + dy) * WIDTH as usize + x + dx;
                    frame[index] = ink;
                    pixels.push(index);
                }
            }
        }
        pixels
    }

    let mut frame = vec![WHITE; FRAME_PIXELS];
    let a = outline(&mut frame, 100, 200, 0);
    let gray = 199 * WIDTH as usize + 100;
    frame[gray] = 0x777777;
    let outside_gray = 250 * WIDTH as usize + 601;
    frame[outside_gray] = 0x777777;
    let bar = SCREEN_PIXELS;
    frame[bar] = 0x222222;
    let mut panel = VirtualPanel::new(&frame);
    let start = Instant::now();
    panel.update(start, &frame, true);
    panel.update(start + SLOW, &frame, false);
    panel.preview(true);

    let mut middle = frame.clone();
    outline(&mut middle, 100, 200, WHITE);
    let b = outline(&mut middle, 300, 200, 0);
    let mut now = start + SLOW;
    panel.request(FrameUpdate::Selection);
    panel.update(now, &middle, true);
    now += PASS * 9;
    panel.update(now, &middle, false);

    let mut current = middle.clone();
    outline(&mut current, 300, 200, WHITE);
    let c = outline(&mut current, 500, 200, 0);
    panel.request(FrameUpdate::Selection);
    panel.update(now, &current, true);
    now += PASS * 9;
    panel.update(now, &current, false);

    // An ordinary content edit between the selection and idle cleanup must
    // survive the idle refresh alongside the grayscale pixel and current outline.
    let content = 230 * WIDTH as usize + 140;
    current[content] = 0;
    current[outside_gray] = 0xaaaaaa;
    panel.request(FrameUpdate::Text);
    panel.update(now, &current, true);
    now += PASS * 9;
    panel.update(now, &current, false);
    let before = panel.pixels().to_vec();
    assert_eq!(before[gray], 0x777777);
    assert_ne!(before[outside_gray], current[outside_gray]);
    assert_eq!(before[content], 0);
    assert!(a.iter().chain(&b).all(|&i| before[i] == WHITE));
    assert!(c.iter().all(|&i| before[i] == 0));

    panel.preview(false);
    assert!(panel.update(now, &current, false));
    assert_eq!(panel.active.as_ref().unwrap().mode, Refresh::Regional);
    let spans: Vec<_> = (0..HEIGHT as usize)
        .flat_map(|y| {
            panel
                .refresh
                .regions()
                .spans(y)
                .map(move |range| (y, range))
        })
        .collect();
    let covered = |i: usize| {
        spans
            .iter()
            .any(|(y, range)| *y == i / WIDTH as usize && range.contains(&(i % WIDTH as usize)))
    };
    assert!(a.iter().chain(&b).all(|&i| covered(i)));
    assert!(
        c.iter().all(|&i| !covered(i)),
        "current outline must not flash"
    );
    assert!(covered(gray));
    assert!(!covered(outside_gray));
    let mut expected = before.clone();
    for (y, range) in &spans {
        let start = y * WIDTH as usize + range.start;
        let end = y * WIDTH as usize + range.end;
        expected[start..end].fill(0);
    }
    assert_eq!(panel.pixels(), expected.as_slice());

    // Keep an unrelated render queued while all four clear phases run.
    let mut queued = current.clone();
    let queued_pixel = 240 * WIDTH as usize + 140;
    queued[queued_pixel] = 0;
    panel.request(FrameUpdate::Content);
    panel.update(now + PASS * 4, &queued, true);
    for (phase, ink) in [0, WHITE, 0, WHITE].into_iter().enumerate() {
        panel.update(now + PASS * (4 + 8 * phase as u32), &queued, false);
        for (y, range) in &spans {
            let start = y * WIDTH as usize + range.start;
            let end = y * WIDTH as usize + range.end;
            expected[start..end].fill(ink);
        }
        assert_eq!(panel.pixels(), expected.as_slice());
        assert_eq!(panel.pixels()[bar], 0x222222);
    }
    panel.update(now + SLOW - PASS, &queued, false);
    assert!(panel.busy());
    panel.update(now + SLOW, &queued, false);
    for (y, range) in &spans {
        let start = y * WIDTH as usize + range.start;
        let end = y * WIDTH as usize + range.end;
        expected[start..end].copy_from_slice(&current[start..end]);
    }
    assert_eq!(panel.pixels(), expected.as_slice());
    assert!(panel.busy(), "queued frame must remain pending");
    panel.update(now + SLOW, &queued, false);
    panel.update(now + SLOW + PARTIAL, &queued, false);
    expected[queued_pixel] = 0;
    assert_eq!(panel.pixels(), expected.as_slice());
    assert!(!panel.update(now + SLOW * 3, &queued, false));
    assert!(!panel.busy());
}
