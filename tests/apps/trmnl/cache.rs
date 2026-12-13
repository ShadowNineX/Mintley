use super::*;

fn slide(pixel: u8) -> Vec<u8> {
    let mut image = Vec::new();
    png::Encoder::new(&mut image, 1, 1)
        .write_header()
        .unwrap()
        .write_image_data(&[pixel])
        .unwrap();
    image
}

#[test]
fn replacing_a_cached_slide_survives_reopen_and_interrupted_publication() {
    let dir = std::env::temp_dir().join(format!("mintley-slides-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("screen.cache");
    let pending = dir.join("screen.next");
    let first = slide(0);
    let second = slide(255);
    save(&path, 100, &first, true).unwrap();
    fs::write(&pending, b"partial").unwrap();
    assert_eq!(load(&path).unwrap(), (100, first));
    save(&path, 200, &second, true).unwrap();
    assert!(!pending.exists());
    assert_eq!(load(&path).unwrap(), (200, second.clone()));
    save(&path, 300, &second, false).unwrap();
    fs::rename(&path, &pending).unwrap();
    assert_eq!(load(&path).unwrap(), (300, second.clone()));
    clear(&path).unwrap();
    assert!(!pending.exists());
    fs::write(&pending, b"partial").unwrap();
    assert!(load(&path).is_err());
    save(&path, 400, &second, true).unwrap();
    save(&path, 500, &vec![0; LIMIT + 1], true).unwrap();
    assert!(!path.exists() && !pending.exists());
    fs::remove_dir(&dir).unwrap();
}
