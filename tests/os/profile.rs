use super::*;

#[test]
fn wifi_profiles_retain_the_selected_radio_and_exact_bytes() {
    for c5 in [false, true] {
        for (ssid, password) in [
            (b"open".as_slice(), b"".as_slice()),
            ("ö,net".as_bytes(), "test-åÄö".as_bytes()),
            (&[b'a'; 32], &[b'x'; 63]),
        ] {
            let profile = Profile::new(ssid, password, c5).unwrap();
            let mut bytes = vec![];
            profile.encode(&mut bytes);
            let saved = Profile::decode(&bytes).unwrap();
            assert!(saved.station() == (ssid, password, c5));
            assert!(profile == saved);
            assert!(bytes.len() <= Profile::MAX_BYTES);
            for end in 0..bytes.len() {
                assert!(Profile::decode(&bytes[..end]).is_none());
            }
        }
    }
}

#[test]
fn corrupt_wifi_records_cannot_turn_a_secured_network_into_an_open_one() {
    for bytes in [
        b"".as_slice(),
        b"\x02\x01\0x",
        b"\x01\xff\0x",
        b"\0\x01\x08x",
        b"\0\x01\0xx",
    ] {
        assert!(Profile::decode(bytes).is_none());
    }
    assert!(Profile::new(b"", b"", false).is_none());
    assert!(Profile::new(b"x\0y", b"", false).is_none());
    assert!(Profile::new(b"x", b"short", true).is_none());
    assert!(Profile::new(b"x", &[b'x'; 64], true).is_none());
}
