use super::*;
use png::ColorType;

#[test]
fn expands_a_four_level_stock_png() {
    let mut encoded = Vec::new();
    let mut encoder = png::Encoder::new(&mut encoded, 4, 1);
    encoder.set_color(ColorType::Grayscale);
    encoder.set_depth(png::BitDepth::Two);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&[0b0001_1011])
        .unwrap();
    let frame = Frame::decode(&encoded).unwrap();
    assert_eq!(
        (0..4)
            .map(|x| frame.bitmap().gray(x, 0))
            .collect::<Vec<_>>(),
        [0, 5, 10, 15]
    );
}

#[test]
fn reads_mono_bmp_and_rejects_truncation() {
    let mut bmp = vec![0u8; 66];
    bmp[..2].copy_from_slice(b"BM");
    bmp[2..6].copy_from_slice(&66u32.to_le_bytes());
    bmp[10..14].copy_from_slice(&62u32.to_le_bytes());
    bmp[14..18].copy_from_slice(&40u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&2u32.to_le_bytes());
    bmp[22..26].copy_from_slice(&1u32.to_le_bytes());
    bmp[26..30].copy_from_slice(&[1, 0, 1, 0]);
    bmp[34..38].copy_from_slice(&4u32.to_le_bytes());
    bmp[58..61].fill(0xff);
    bmp[62] = 0b0100_0000;
    let frame = Frame::decode(&bmp).unwrap();
    assert_eq!(frame.bitmap().gray(0, 0), 0);
    assert_eq!(frame.bitmap().gray(1, 0), 15);
    assert!(Frame::decode(&bmp[..62]).is_err());
}

#[test]
fn decoded_image_budget_accepts_both_orientations_and_rejects_oversize() {
    for size in [Size::new(1872, 1404), Size::new(1404, 1872)] {
        assert_eq!(Frame::new(size).unwrap().packed.len(), 1_314_144);
    }
    for size in [
        Size::new(0, 1),
        Size::new(1873, 1),
        Size::new(1, 1873),
        Size::new(1872, 1405),
        Size::new(u32::MAX, u32::MAX),
    ] {
        assert!(Frame::new(size).is_err());
    }
}
