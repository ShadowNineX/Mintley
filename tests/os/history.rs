use super::*;

#[test]
fn arrows_recall_submissions_and_restore_the_unsubmitted_draft() {
    let mut history = History::default();
    assert_eq!(history.older(b"draft"), None);
    history.remember(b"pwd");
    history.remember(b"ls -lah");
    assert_eq!(history.older("echo ö".as_bytes()), Some(&b"ls -lah"[..]));
    assert_eq!(history.older(b"ls -la"), Some(&b"pwd"[..]));
    assert_eq!(history.older(b"pwd"), None);
    assert_eq!(history.newer(), Some(&b"ls -lah"[..]));
    assert_eq!(history.newer(), Some("echo ö".as_bytes()));
    assert_eq!(history.newer(), None);
    history.older(b"different");
    assert_eq!(history.newer(), Some(&b"different"[..]));
    history.older(b"abandoned");
    history.reset();
    assert_eq!(history.newer(), None);
    assert_eq!(history.older(b""), Some(&b"ls -lah"[..]));
    assert_eq!(history.newer(), Some(&b""[..]));
}

#[test]
fn recall_is_bounded_private_and_per_session() {
    let mut history = History::default();
    for index in 0..=LIMIT {
        history.remember(format!("echo {index}").as_bytes());
    }
    history.remember(format!("echo {LIMIT}").as_bytes());
    for line in [
        "",
        " ",
        " echo private",
        "wifi connect 1",
        "wifi    connect name extra",
    ] {
        history.remember(line.as_bytes());
    }
    for index in (1..=LIMIT).rev() {
        assert_eq!(history.older(b""), Some(format!("echo {index}").as_bytes()));
    }
    assert_eq!(history.older(b""), None);
    assert_eq!(History::default().older(b""), None);
}

#[test]
fn arrow_sequences_can_cross_reads_and_other_escape_keys_are_swallowed() {
    let mut decoder = Escape::default();
    let mut keys = Vec::new();
    for chunk in [
        b"\x1b[".as_slice(),
        b"A\x1bOB\x1bO",
        b"A\x1b[1;5B\x1b[C\x1b[3~a\x1b[\x03",
    ] {
        keys.extend(
            chunk
                .iter()
                .map(|&b| decoder.feed(b))
                .filter(|k| k != &Key::Ignore),
        );
    }
    assert_eq!(
        keys,
        [
            Key::Older,
            Key::Newer,
            Key::Older,
            Key::Newer,
            Key::Byte(b'a'),
            Key::Byte(3)
        ]
    );
}
