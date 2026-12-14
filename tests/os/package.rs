use super::*;

#[test]
fn upload_is_session_local_bounded_and_consumed_exactly_once() {
    let id = crate::apps::UserAppId::parse("test-upload").unwrap();
    let mut upload = Upload::default();
    let mut other = Upload::default();
    upload.begin(id, MAX_PACKAGE_BYTES).unwrap();
    assert!(other.finish().is_err());
    let chunk = "aB".repeat(crate::apps::LOAD_CHUNK_BYTES);
    for offset in (0..MAX_PACKAGE_BYTES).step_by(chunk.len() / 2) {
        let count = (MAX_PACKAGE_BYTES - offset).min(chunk.len() / 2);
        assert_eq!(upload.receive(&chunk[..count * 2]), Ok(offset + count));
    }
    assert_eq!(upload.finish(), Ok((id, vec![0xab; MAX_PACKAGE_BYTES])));
    assert_eq!(upload.finish(), Err(Failure::Transfer));
}

#[test]
fn interrupted_or_invalid_upload_cannot_be_committed() {
    let id = crate::apps::UserAppId::parse("test-upload").unwrap();
    let mut upload = Upload::default();
    for input in ["", "a", "+a", "00gg", "ø", "123456"] {
        upload.begin(id, 2).unwrap();
        assert_eq!(upload.receive(input), Err(Failure::Transfer));
        assert!(!upload.active());
    }
    upload.begin(id, 100).unwrap();
    assert!(
        upload
            .receive(&"00".repeat(crate::apps::LOAD_CHUNK_BYTES + 1))
            .is_err()
    );
    upload.begin(id, 2).unwrap();
    upload.receive("00").unwrap();
    assert!(upload.finish().is_err());
    assert!(upload.receive("ff").is_err());
    for size in [0, MAX_PACKAGE_BYTES + 1] {
        upload.begin(id, 1).unwrap();
        upload.receive("00").unwrap();
        assert!(upload.begin(id, size).is_err());
        assert!(upload.finish().is_err());
    }
    upload.begin(id, 1).unwrap();
    upload.cancel();
    assert!(upload.finish().is_err());
}

#[test]
fn compression_is_lossless_and_never_expands_an_app() {
    for data in [b"\0asm".to_vec(), vec![42; MAX_MODULE_BYTES]] {
        let bytes = pack(&data).unwrap();
        assert!(bytes.len() <= data.len());
        assert_eq!(&*decode(&bytes).unwrap(), &data);
    }
    assert!(matches!(pack(b"\0asm"), Ok(Cow::Borrowed(_))));
    assert!(pack(&[0; 4096]).unwrap().len() < 100);
}

#[test]
fn invalid_checksums_overflow_and_trailing_members_are_rejected() {
    let mut bytes = pack(&[1; 1000]).unwrap().into_owned();
    assert!(decode(&bytes[..bytes.len() - 1]).is_err());
    assert!(decode(&[&bytes[..], &bytes[..]].concat()).is_err());
    let end = bytes.len();
    bytes[end - 6] ^= 0x01;
    assert!(decode(&bytes).is_err());
    let mut encoder = GzEncoder::new(Vec::new(), Compression::best());
    encoder.write_all(&[0; MAX_MODULE_BYTES + 1]).unwrap();
    assert!(decode(&encoder.finish().unwrap()).is_err());
}

#[test]
fn signed_declarations_and_image_are_authenticated() {
    let id = crate::apps::UserAppId::parse("clock-test").unwrap();
    let bytes = sign(id, 4, 0x83, 7, b"\0asm\x01\0\0\0", &[42; 32]).unwrap();
    let pkg = verify(&bytes).unwrap().unwrap();
    assert_eq!(
        (pkg.id, pkg.version, pkg.permissions, pkg.services),
        (id, 4, 0x83, 7)
    );
    assert_eq!(pkg.image, b"\0asm\x01\0\0\0");
    for offset in [8, 28, 36, 38, 40, 76, bytes.len() - 1] {
        let mut tampered = bytes.clone();
        tampered[offset] ^= 1;
        assert!(verify(&tampered).is_err(), "offset {offset}");
    }
    assert!(verify(&bytes[..bytes.len() - 1]).is_err());
    assert!(verify(&[bytes.as_slice(), &[0]].concat()).is_err());
    assert!(sign(id, 0, 0, 0, b"x", &[0; 32]).is_err());
    assert!(sign(id, 1, 0x100, 0, b"x", &[0; 32]).is_err());
    assert!(verify(b"\0asm").unwrap().is_none());
}

#[test]
fn identity_is_scoped_to_app_key_and_installation() {
    let a = crate::apps::UserAppId::parse("a").unwrap();
    let b = crate::apps::UserAppId::parse("b").unwrap();
    let first = identity(a, &[1; 32], Some(&[2; 32]));
    assert_eq!(first, identity(a, &[1; 32], Some(&[2; 32])));
    assert_ne!(first, identity(a, &[3; 32], Some(&[2; 32])));
    assert_ne!(first, identity(a, &[1; 32], Some(&[3; 32])));
    assert_ne!(first, identity(b, &[1; 32], Some(&[2; 32])));
}

#[test]
fn signed_updates_require_same_app_key_and_newer_version() {
    let id = crate::apps::UserAppId::parse("clock-test").unwrap();
    let other = crate::apps::UserAppId::parse("other").unwrap();
    let make =
        |id, version, seed| sign(id, version, 0, 0, b"\0asm\x01\0\0\0", &[seed; 32]).unwrap();
    let old = make(id, 2, 1);
    assert!(check_update(id, &old, &make(id, 3, 1)).unwrap());
    assert!(check_update(id, &old, &make(id, 2, 1)).is_err());
    assert!(check_update(id, &old, &make(id, 1, 1)).is_err());
    assert!(check_update(id, &old, &make(id, 3, 2)).is_err());
    assert!(check_update(id, &old, &make(other, 3, 1)).is_err());
    assert!(check_update(id, &old, b"\0asm").is_err());
    assert!(!check_update(id, b"\0asm", &make(id, 1, 1)).unwrap());
}

#[test]
fn development_manifest_has_canonical_identity_and_cannot_replace_signed() {
    let id = crate::apps::UserAppId::parse("dev-app").unwrap();
    let image = [42; 1024];
    let gzip = pack(&image).unwrap();
    let raw = develop(id, 1, 0x81, 3, &image).unwrap();
    let compressed = develop(id, 1, 0x81, 3, &gzip).unwrap();
    let p = parse(&raw).unwrap();
    let q = parse(&compressed).unwrap();
    assert_eq!(p.image, image);
    assert_eq!(p.kind, q.kind);
    assert_eq!(
        (p.id, p.version, p.permissions, p.services),
        (Some(id), 1, 0x81, 3)
    );
    assert!(matches!(p.kind, Kind::Development(_)));
    assert_ne!(
        p.kind,
        parse(&develop(id, 1, 0x80, 3, &image).unwrap())
            .unwrap()
            .kind
    );
    assert_ne!(
        p.kind,
        parse(&develop(id, 1, 0x81, 2, &image).unwrap())
            .unwrap()
            .kind
    );
    assert_ne!(
        p.kind,
        parse(&develop(id, 2, 0x81, 3, &image).unwrap())
            .unwrap()
            .kind
    );
    assert_ne!(
        p.kind,
        parse(&develop(id, 1, 0x81, 3, &[41; 1024]).unwrap())
            .unwrap()
            .kind
    );
    let signed = sign(id, 1, 0, 0, &image, &[42; 32]).unwrap();
    assert!(matches!(parse(&signed).unwrap().kind, Kind::Signed(_)));
    assert!(check_update(id, &signed, &raw).is_err());
    let legacy = parse(&image).unwrap();
    assert!(matches!(legacy.kind, Kind::Legacy));
    assert_eq!((legacy.permissions, legacy.services), (0, 0));
    assert!(parse(&raw[..raw.len() - 1]).is_err());
    assert!(parse(&[raw.as_slice(), &[0]].concat()).is_err());
    assert!(develop(id, 0, 0, 0, &image).is_err());
}
