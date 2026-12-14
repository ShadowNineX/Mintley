use super::*;

#[test]
fn extra_cursor_passes_drive_only_the_vacated_lanes() {
    let row = std::array::from_fn(|i| (i % 256) as u8);
    let mut out = [0xff; ROW_BYTES];
    for n in 3..=8 {
        let mode = Refresh::Marker(crate::display::MarkerErase::new(n).unwrap());
        for pass in 0..mode.partial_passes().unwrap() {
            partial_row(mode, pass, &row, &mut out);
            for (&source, &actual) in row.iter().zip(&out) {
                for shift in [0, 2, 4, 6] {
                    let lane = (source >> shift) & 3;
                    if lane != 3 {
                        let expected = if pass < 3 || lane == 2 { lane } else { 0 };
                        assert_eq!((actual >> shift) & 3, expected);
                    }
                }
            }
        }
    }
    for mode in [Refresh::StrongPartial, Refresh::TextPartial] {
        partial_row(mode, 7, &row, &mut out);
        assert_eq!(row, out);
    }
}

#[test]
fn every_pair_of_one_bit_groups_matches_the_x_lane_order() {
    for old in 0..=u8::MAX {
        for new in 0..=u8::MAX {
            let bytes = drive(old, new);
            for x in 0..8 {
                let bit = 0x80 >> x;
                let expected = match (old & bit != 0, new & bit != 0) {
                    (true, false) => 1,
                    (false, true) => 2,
                    _ => 0,
                };
                assert_eq!((bytes[1 - x / 4] >> (2 * (x % 4))) & 3, expected);
            }
        }
    }
}

#[test]
fn native_scan_agrees_with_the_virtual_panel_for_every_pixel_and_pass_type() {
    let last = (0..gray4::FRAME_BYTES)
        .map(|i| (i * 43) as u8)
        .collect::<Vec<_>>();
    let mut next = last.clone();
    for y in [0, 1, 5, 414, 1402, 1403] {
        for x in 0..WIDTH as i32 {
            gray4::put(&mut next, x, y, ((x * 7 + y) & 15) as u8);
        }
    }
    let mut data = vec![255; FRAME_BYTES];
    let mut planes = vec![0; FRAME_BYTES];
    for mode in [
        Refresh::Partial,
        Refresh::StrongPartial,
        Refresh::TextPartial,
    ] {
        assert!(encode(&last, &next, mode, &mut data));
        assert!(gray4::transition(&last, &next, &mut planes, mode));
        let (before, after) = planes.split_at(gray4::MASK_BYTES);
        for (y, row) in data.as_chunks::<ROW_BYTES>().0.iter().enumerate() {
            for x in 0..WIDTH as usize {
                let i = (y * WIDTH as usize + x) / 8;
                let bit = 0x80 >> (x % 8);
                let changed = (before[i] ^ after[i]) & bit != 0;
                let expected = if changed {
                    1 + u8::from(after[i] & bit != 0)
                } else {
                    0
                };
                assert_eq!((row[ROW_BYTES - 1 - x / 4] >> (2 * (x % 4))) & 3, expected);
            }
        }
    }
    assert!(!encode(&next, &next, Refresh::Partial, &mut data));
    assert!(data.iter().all(|&b| b == 0));
}

#[test]
fn full_scan_preserves_the_x_clear_and_grayscale_sequence() {
    use FullPass::{Gray, Solid};
    for (slow, clears) in [(false, 16), (true, 32)] {
        let steps = full_passes(slow).collect::<Vec<_>>();
        assert_eq!(steps.len(), clears + 11);
        for (i, &pass) in steps[..clears].iter().enumerate() {
            assert_eq!(pass, Solid(if i % 16 < 8 { 0x55 } else { 0xaa }));
        }
        assert_eq!(steps[clears], Solid(0));
        for pass in 0..9 {
            assert_eq!(steps[clears + 1 + pass], Gray(pass));
        }
        assert_eq!(steps[clears + 10], Solid(0));
    }
}

#[test]
fn all_sixteen_shades_follow_the_given_waveform_on_each_mirrored_lane() {
    let source = std::array::from_fn(|i| (i * 43) as u8);
    let mut row = [0xff; ROW_BYTES];
    for selected in 0..16 {
        let waveform = std::array::from_fn(|i| if i / 9 == selected { (i % 3) as u8 } else { 0 });
        for pass in 0..9 {
            gray_row(&gray_lut(&waveform, pass), &source, &mut row);
            for x in 0..WIDTH as usize {
                let shade = (source[x / 2] >> (4 - 4 * (x % 2))) & 15;
                let code = (row[ROW_BYTES - 1 - x / 4] >> (2 * (x % 4))) & 3;
                assert_eq!(code, waveform[shade as usize * 9 + pass]);
            }
        }
    }
}

#[test]
fn regional_gate_clips_each_corner_and_preserves_every_other_drive_as_neutral() {
    use super::super::{FrameUpdate, RefreshPolicy};
    let mut policy = RefreshPolicy::default();
    let mut frame = vec![255; gray4::FRAME_BYTES];
    let card = |frame: &mut [u8], x: i32, y: i32, ink: u8| {
        for j in 0..16 {
            for i in 0..23 {
                if i == 0 || j == 0 || i == 22 || j == 15 {
                    gray4::put(frame, x + i, y + j, ink);
                }
            }
        }
    };
    let mut last = (0, 0);
    card(&mut frame, last.0, last.1, 0);
    for dest in [(1849, 1388), (0, 0), (600, 400)] {
        let mut next = frame.clone();
        card(&mut next, last.0, last.1, 15);
        card(&mut next, dest.0, dest.1, 0);
        // A separate tiny status change must never bridge the two boxes.
        gray4::put(&mut next, 300, 75, 0);
        assert_eq!(
            policy.next(&frame, &next, FrameUpdate::Selection, true),
            Some(Refresh::TextPartial)
        );
        frame = next;
        last = dest;
    }
    assert_eq!(policy.settle(), Some(Refresh::Regional));
    let mut mask = vec![255; FRAME_BYTES];
    region_mask(policy.regions(), &mut mask);
    for (y, line) in mask.as_chunks::<ROW_BYTES>().0.iter().enumerate() {
        for ink in [0x55, 0xaa, 0x24, 0] {
            let mut row = [ink; ROW_BYTES];
            gate(&mut row, line);
            for (x, &value) in row.iter().rev().enumerate() {
                let inside = (y < 18 && x < 7) || (y >= 1386 && x >= ROW_BYTES - 7);
                assert_eq!(value, if inside { ink } else { 0 }, "byte {x}, row {y}");
            }
        }
    }
    assert_eq!(policy.settle(), None);
}
