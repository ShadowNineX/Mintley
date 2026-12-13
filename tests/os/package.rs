use super::*;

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
