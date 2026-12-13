use super::*;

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
fn ignores_repaints_and_periodically_cleans_the_panel() {
    let last = [1, 1, 1, 1, 1];
    let next = [1, 2, 1, 2, 1];
    assert_eq!(plan(&[], &last, 0, false), Some(Waveform::Slow));
    assert_eq!(plan(&last, &last, 8, true), None);
    assert_eq!(plan(&last, &next, 7, false), Some(Waveform::Fast(1..4)));
    assert_eq!(plan(&last, &next, 7, true), Some(Waveform::Fast(0..5)));
    assert_eq!(plan(&last, &next, 8, false), Some(Waveform::Slow));
}

#[test]
fn single_row_dirt_at_either_edge_has_a_valid_clip() {
    let last = [0; 4];
    assert_eq!(
        plan(&last, &[1, 0, 0, 0], 1, false),
        Some(Waveform::Fast(0..2))
    );
    assert_eq!(
        plan(&last, &[0, 0, 0, 1], 1, false),
        Some(Waveform::Fast(2..4))
    );
}
