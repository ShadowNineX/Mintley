use super::*;

#[test]
fn rotation_reorients_the_image_without_changing_its_data() {
    let bitmap = Bitmap::from_gray4(2, 3, &[0x21, 0x43, 0x65]).unwrap();
    let expected = [
        ((2, 3), [1, 2, 3, 4, 5, 6]),
        ((3, 2), [5, 3, 1, 6, 4, 2]),
        ((2, 3), [6, 5, 4, 3, 2, 1]),
        ((3, 2), [2, 4, 6, 1, 3, 5]),
    ];
    for (rotation, (size, values)) in Rotation::ALL.into_iter().zip(expected) {
        let rotated = bitmap.rotated(rotation);
        assert_eq!(rotated.size(), size);
        for (index, expected) in values.into_iter().enumerate() {
            assert_eq!(
                rotated.gray(index as u32 % size.0, index as u32 / size.0),
                expected
            );
        }
    }
}
