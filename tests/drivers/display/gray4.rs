use super::*;

#[test]
fn text_drives_each_changed_shade_even_after_a_different_waveform() {
    // Cover every pair of Gray4 values, both nibbles, and every cutoff.
    for from in 0u8..=15 {
        for to in 0u8..=15 {
            let old = [from * 17; 4];
            let new = [to * 17; 4];
            for cutoffs in [thresholds(0), thresholds(1), [7, 7]] {
                let (black, white) = text_transition(&old, &new, cutoffs);
                assert_eq!(black & white, 0);
                if from == to {
                    assert_eq!(black | white, 0);
                } else {
                    assert_eq!(black | white, 255);
                    for (shift, cutoff) in [(7, cutoffs[0]), (6, cutoffs[1])] {
                        assert_eq!((white >> shift) & 1, u8::from(to > cutoff));
                    }
                }
            }
        }
    }
}

#[test]
fn only_the_status_strip_can_skip_the_idle_cleanup() {
    let last = vec![255; FRAME_BYTES];
    let mut next = last.clone();
    put(&mut next, 10, 67, 1);
    assert!(status_only(&last, &next));
    assert!(!status_only(&[], &next));
    put(&mut next, 10, 68, 1);
    assert!(!status_only(&last, &next));
}

#[test]
fn packed_pixels_preserve_the_other_nibble_and_clip_to_the_panel() {
    let mut bytes = [0xff; ROW_BYTES * 2];
    put(&mut bytes, 0, 0, 0);
    assert_eq!(bytes[0], 0x0f);
    put(&mut bytes, 1, 0, 7);
    put(&mut bytes, WIDTH as i32 - 1, 0, 8);
    put(&mut bytes, 0, 1, 12);
    put(&mut bytes, WIDTH as i32, 0, 0);
    put(&mut bytes, -1, 1, 0);
    put(&mut bytes, 0, -1, 0);
    put(&mut bytes, 0, HEIGHT as i32, 0);
    assert_eq!(bytes[0], 0x07);
    assert_eq!(bytes[ROW_BYTES - 1], 0xf8);
    assert_eq!(bytes[ROW_BYTES], 0xcf);
    assert_eq!(FRAME_BYTES, 1_314_144);
}

#[test]
fn preview_updates_each_changed_pixel_and_leaves_the_rest_idle() {
    let mut previous = vec![0x78; FRAME_BYTES];
    let mut next = previous.clone();
    let mut scratch = vec![0xff; MASK_BYTES * 2];
    assert!(!preview(&previous, &next, &mut scratch));
    for (x, y) in [(0, 0), (27, 24), (212, 318), (213, 318), (1871, 1403)] {
        put(&mut previous, x, y, 0);
        put(&mut next, x, y, 15);
    }
    assert!(preview(&previous, &next, &mut scratch));
    let (a, b) = scratch.split_at(MASK_BYTES);
    assert_eq!(a[0] ^ b[0], 0x80);
    assert_eq!(a[MASK_BYTES - 1] ^ b[MASK_BYTES - 1], 1);
    assert_eq!(
        a.iter()
            .zip(b)
            .map(|(a, b)| (a ^ b).count_ones())
            .sum::<u32>(),
        5
    );
    assert_eq!(next[318 * ROW_BYTES + 106], 0xff);
}

#[test]
fn preview_keeps_pale_selection_fills_visible_and_preserves_every_source_shade() {
    let white = [0xff; 8];
    let mut scratch = [0; 4];
    let fills = [0xee; 8];
    assert!(preview(&white, &fills, &mut scratch));
    assert_ne!(scratch[2], 0);
    assert_ne!(scratch[2], 255);
    let mut shades = [0; 8];
    for shade in 0..16 {
        put(&mut shades, shade, 0, shade as u8);
    }
    let copy = shades;
    preview(&fills, &shades, &mut scratch);
    assert_eq!(shades, copy);
}
