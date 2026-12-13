use super::*;

#[test]
fn decodes_pages_with_utf8_and_an_optional_body() {
    assert_eq!(
        decode_page("MINTLEY PAGE 4e6f746573 48656a0ac3a5"),
        Page::new("Notes", "Hej\nå")
    );
    assert_eq!(
        decode_page("MINTLEY PAGE 4e6f746573 \r\n"),
        Page::new("Notes", "")
    );
    assert_eq!(decode_page("MINTLEY PAGE 4e 00"), None);
    assert_eq!(decode_page("MINTLEY PAGE 4e f"), None);
}

#[test]
fn decodes_bounded_toasts_without_control_characters() {
    assert_eq!(
        decode_toast("MINTLEY TOAST 48656a20c3a5"),
        Toast::new("Hej å")
    );
    assert_eq!(decode_toast("MINTLEY TOAST 480a"), None);
    assert_eq!(decode_toast("MINTLEY TOAST ff"), None);
    assert_eq!(
        Toast::new(core::str::from_utf8(&[b'x'; MAX_TOAST_BYTES + 1]).unwrap()),
        None
    );
}
