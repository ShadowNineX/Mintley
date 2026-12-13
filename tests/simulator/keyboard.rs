use super::*;

#[test]
fn grid_keys_and_focus_loss_do_not_queue_a_stray_activation() {
    let mut keyboard = Keyboard::default();
    keyboard.set_key_state(Key::Down, true);
    keyboard.set_key_state(Key::PageUp, true);
    assert_eq!(keyboard.next(true), Some(Shortcut::Vertical(1)));
    assert_eq!(keyboard.next(true), Some(Shortcut::Page(-1)));
    keyboard.set_key_state(Key::Enter, true);
    assert_eq!(keyboard.next(false), None);
    assert_eq!(keyboard.next(true), None);
}

#[test]
fn quick_key_taps_are_queued_once_in_order() {
    let mut keyboard = Keyboard::default();
    keyboard.set_key_state(Key::S, true);
    keyboard.set_key_state(Key::S, true);
    keyboard.set_key_state(Key::S, false);
    keyboard.set_key_state(Key::Key1, true);
    keyboard.set_key_state(Key::Key1, false);
    assert_eq!(keyboard.next(true), Some(Shortcut::Sleep));
    assert_eq!(keyboard.next(true), Some(Shortcut::Touch(Zone::Left)));
    assert_eq!(keyboard.next(true), None);
}

#[test]
fn fast_chord_presses_and_releases_survive_one_window_update() {
    let mut keyboard = Keyboard::default();
    keyboard.set_key_state(Key::F2, true);
    keyboard.set_key_state(Key::F2, true);
    keyboard.set_key_state(Key::F2, false);
    assert_eq!(keyboard.next_chord(), Some(Some(Chord::CenterRight)));
    assert_eq!(keyboard.next_chord(), Some(None));
    assert_eq!(keyboard.next_chord(), None);

    keyboard.set_typing(true);
    keyboard.set_key_state(Key::B, true);
    keyboard.add_char('b' as u32);
    keyboard.set_key_state(Key::B, false);
    assert_eq!(keyboard.next_chord(), None);
    assert_eq!(keyboard.next(true), Some(Shortcut::Character('b')));
}

#[test]
fn typing_keeps_text_separate_from_panel_shortcuts() {
    let mut keyboard = Keyboard::default();
    keyboard.set_typing(true);
    keyboard.set_key_state(Key::S, true);
    keyboard.add_char('S' as u32);
    keyboard.set_key_state(Key::Key1, true);
    keyboard.add_char('1' as u32);
    keyboard.add_char('å' as u32);
    keyboard.set_key_state(Key::Right, true);
    assert_eq!(keyboard.next(true), Some(Shortcut::Character('S')));
    assert_eq!(keyboard.next(true), Some(Shortcut::Character('1')));
    assert_eq!(keyboard.next(true), Some(Shortcut::Character('å')));
    assert_eq!(keyboard.next(true), Some(Shortcut::Move(1)));
    assert_eq!(keyboard.next(true), None);
}

#[cfg(windows)]
#[test]
fn windows_character_input_combines_utf16_pairs_across_updates() {
    let mut keyboard = Keyboard::default();
    keyboard.set_typing(true);
    let [high, low] = [0xd83d, 0xde42];
    keyboard.add_char(high);
    assert_eq!(keyboard.next(true), None);
    keyboard.add_char(low);
    assert_eq!(keyboard.next(true), Some(Shortcut::Character('🙂')));

    keyboard.add_char(high);
    assert_eq!(keyboard.next(false), None);
    keyboard.add_char(low);
    assert_eq!(keyboard.next(true), None);
}

#[cfg(windows)]
#[test]
fn windows_character_input_works_without_duplicating_native_keys() {
    let mut keyboard = Keyboard::default();
    keyboard.add_char('S' as u32);
    assert_eq!(keyboard.next(true), Some(Shortcut::Sleep));

    keyboard.set_key_state(Key::S, true);
    keyboard.set_key_state(Key::S, false);
    keyboard.add_char('s' as u32);
    assert_eq!(keyboard.next(true), Some(Shortcut::Sleep));
    assert_eq!(keyboard.next(true), None);
}
