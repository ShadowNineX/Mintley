use super::*;
#[path = "../services/temp.rs"]
mod temp;
use temp::TestDir;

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
    let dir = TestDir::new();
    let path = dir.join("screen.cache");
    let pending = dir.join("screen.next");
    let first = slide(0);
    let second = slide(255);
    save(&path, 100, &first, true, || {}).unwrap();
    fs::write(&pending, b"partial").unwrap();
    assert_eq!(load(&path).unwrap(), (100, first));
    save(&path, 200, &second, true, || {}).unwrap();
    assert!(!pending.exists());
    assert_eq!(load(&path).unwrap(), (200, second.clone()));
    save(&path, 300, &second, false, || {}).unwrap();
    fs::rename(&path, &pending).unwrap();
    assert_eq!(load(&path).unwrap(), (300, second.clone()));
    clear(&path).unwrap();
    assert!(!pending.exists());
    fs::write(&pending, b"partial").unwrap();
    assert!(load(&path).is_err());
    save(&path, 400, &second, true, || {}).unwrap();
    save(&path, 500, &vec![0; LIMIT + 1], true, || {}).unwrap();
    assert!(!path.exists() && !pending.exists());
}

#[test]
fn small_slides_yield_between_sector_aligned_blocks() {
    struct Sink {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl Write for Sink {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            assert!(data.len() <= WRITE_BLOCK);
            assert!(
                (self.bytes.len() + HEADER).is_multiple_of(WRITE_BLOCK) || self.bytes.is_empty()
            );
            if self.bytes.len() + data.len() > self.limit {
                return Err(io::ErrorKind::StorageFull.into());
            }
            self.bytes.extend_from_slice(data);
            Ok(data.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let image = (0..LIMIT).map(|i| (i % 251) as u8).collect::<Vec<_>>();
    for size in [
        1,
        WRITE_BLOCK - HEADER,
        WRITE_BLOCK - HEADER + 1,
        2 * WRITE_BLOCK,
        LIMIT,
    ] {
        let mut pauses = 0;
        let mut sink = Sink {
            bytes: vec![],
            limit: LIMIT,
        };
        write_image(&mut sink, &image[..size], || pauses += 1).unwrap();
        assert_eq!(sink.bytes, &image[..size]);
        assert_eq!(pauses, (size + HEADER).div_ceil(WRITE_BLOCK) - 1);
    }
    let mut sink = Sink {
        bytes: vec![],
        limit: WRITE_BLOCK,
    };
    let mut pauses = 0;
    assert_eq!(
        write_image(&mut sink, &image, || pauses += 1)
            .unwrap_err()
            .kind(),
        io::ErrorKind::StorageFull
    );
    assert_eq!(pauses, 1);
}

#[test]
fn interrupted_replacement_keeps_the_only_recoverable_slide() {
    let dir = TestDir::new();
    let path = dir.join("screen.cache");
    let first = slide(0);
    save(&path, 100, &first, true, || {}).unwrap();
    fs::rename(&path, path.with_extension("next")).unwrap();
    let mut replacement = slide(255);
    replacement.resize(WRITE_BLOCK * 2, 0);
    // Simulate interruption after the first block while only .next had survived.
    let stopped = std::panic::catch_unwind(|| {
        save(&path, 200, &replacement, true, || {
            panic!("simulated power loss")
        })
        .unwrap();
    });
    assert!(stopped.is_err());
    assert_eq!(load(&path).unwrap(), (100, first));
    clear(&path).unwrap();
}

#[test]
fn large_cloud_slides_do_not_reach_the_flash_writer_or_revive_old_frames() {
    let dir = TestDir::new();
    let path = dir.join("screen.cache");
    let pending = path.with_extension("next");
    let mut slide = slide(0);
    save(&path, 100, &slide, true, || {}).unwrap();
    fs::copy(&path, &pending).unwrap();
    for size in [8192 - HEADER + 1, 305 * 1024, 400 * 1024] {
        slide.resize(size, 0);
        for changed in [true, false] {
            save(&path, 200, &slide, changed, || {
                panic!("large slide reached the writer")
            })
            .unwrap();
            assert!(!path.exists() && !pending.exists());
        }
    }
    // A previous firmware's large cache must not be reloaded after a cold boot.
    fs::write(&path, &slide).unwrap();
    assert_eq!(load(&path).unwrap_err().kind(), io::ErrorKind::InvalidData);
    clear(&path).unwrap();
}
