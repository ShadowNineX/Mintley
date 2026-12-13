extern crate std;

use super::*;

#[test]
fn horizontal_movement_wraps_inside_each_visible_row() {
    for locale in [Locale::Us, Locale::Swedish] {
        for mode in [Mode::Lower, Mode::Upper, Mode::Symbols] {
            let mut input = Keyboard::new(locale);
            input.state.mode = mode;
            for row in 0..ROW_COUNT {
                let first = (row * COLUMNS) as i32;
                let len = input.state().row_len(row) as i32;
                input.state.focus = first;
                input.move_focus(-1);
                assert_eq!(input.state().focus, first + len - 1);
                input.move_focus(1);
                assert_eq!(input.state().focus, first);
                input.move_focus(len * 3 + 1);
                assert_eq!(input.state().focus, first + 1);
            }
            assert!(input.password().is_empty());
        }
    }
}

#[test]
fn swipe_changes_rows_and_clamps_to_the_last_visible_key() {
    let mut input = Keyboard::default();
    input.move_row(-1);
    assert_eq!(input.state().focus, 0);
    input.move_focus(9);
    input.move_row(2);
    assert_eq!(input.state().focus, 32);
    assert_eq!(input.state().label(33), None);
}

#[test]
fn keypad_activates_letters_caps_symbols_and_space() {
    let mut input = Keyboard::default();
    assert_eq!(input.select(), Some(Action::Editing));
    assert_eq!(input.activate(48), Some(Action::Editing));
    assert_eq!(input.state().label(12), Some(Label::Character('Q')));
    input.activate(12);
    input.activate(49);
    assert_eq!(input.state().mode, Mode::Symbols);
    assert_eq!(input.state().row_len(3), 2);
    assert_eq!(input.state().label(49), Some(Label::Text("ABC")));
    input.activate(0);
    input.activate(50);
    assert_eq!(input.password(), b"qQ! ");
    input.activate(49);
    assert_eq!(input.state().mode, Mode::Upper);
}

#[test]
fn submission_checks_length_and_reports_only_masked_state() {
    let mut input = Keyboard::new(Locale::Swedish);
    for character in ['å', 'ä', 'ö'] {
        input.type_char(character);
    }
    assert_eq!(input.activate(53), Some(Action::Editing));
    assert!(input.state().invalid);
    for control in ['\n', '\0', '\u{0085}'] {
        input.type_char(control);
    }
    assert_eq!(input.state().len, 3);
    assert!(input.state().invalid);
    input.type_char('Å');
    assert_eq!(input.select(), Some(Action::Submit));
    assert_eq!(input.password(), "åäöÅ".as_bytes());
    let line = std::format!("{}", input.state());
    assert_eq!(line, "MINTLEY KEYBOARD 53 lower 4 0 sv");
    assert_eq!(State::from_line(&line), Some(input.state()));
    input.delete();
    assert_eq!(input.state().len, 3);
    assert_eq!(&input.buffer[6..8], &[0, 0]);
    assert_eq!(input.activate(52), Some(Action::Cancel));
}

#[test]
fn bounds_editing_and_rejects_malformed_reports() {
    let mut input = Keyboard::default();
    for _ in 0..62 {
        input.type_char('x');
    }
    input.type_char('å');
    assert_eq!(input.state().len, 62);
    input.type_char('x');
    assert_eq!(input.state().len, 63);
    for line in [
        CLOSED,
        SUBMITTED,
        "MINTLEY KEYBOARD 12 lower 0 0",
        "MINTLEY KEYBOARD 44 lower 0 0 us",
        "MINTLEY KEYBOARD 12 lower 64 0 us",
        "MINTLEY KEYBOARD 12 upper 3 2 sv",
        "MINTLEY KEYBOARD 12 symbols 2 0 sv extra",
        "MINTLEY KEYBOARD 12 lower 0 0 se",
    ] {
        assert_eq!(State::from_line(line), None);
    }
}

#[test]
fn swedish_geometry_and_layout_switch_preserve_the_editor() {
    let mut input = Keyboard::default();
    assert_eq!(input.state().locale, Locale::Us);
    assert_eq!(input.state().label(54), Some(Label::Text("US")));
    assert_eq!(input.state().action_at(1, 10), None);
    assert_eq!(
        input.activate(54),
        Some(Action::SelectLayout(Locale::Swedish))
    );
    assert_eq!(input.state().locale, Locale::Us);
    input.set_locale(Locale::Swedish);
    assert_eq!(input.state().label(54), Some(Label::Text("Svenska")));
    assert_eq!(input.state().action_at(1, 10), Some(22));
    assert_eq!(input.state().action_at(2, 9), Some(33));
    assert_eq!(input.state().action_at(2, 10), Some(34));
    assert_eq!(input.state().label(22), Some(Label::Character('å')));
    assert_eq!(input.state().label(33), Some(Label::Character('ö')));
    assert_eq!(input.state().label(34), Some(Label::Character('ä')));
    input.activate(48);
    assert_eq!(input.state().label(22), Some(Label::Character('Å')));
    assert_eq!(input.state().label(33), Some(Label::Character('Ö')));
    input.activate(34);
    input.set_locale(Locale::Us);
    assert_eq!(input.state().focus, 32);
    assert_eq!(input.state().mode, Mode::Upper);
    assert_eq!(input.password(), "Ä".as_bytes());
}

#[test]
fn backspace_removes_only_one_scalar_without_normalizing() {
    let mut input = Keyboard::default();
    input.type_char('e');
    input.type_char('\u{0301}');
    input.type_char('🦊');
    assert_eq!(input.password(), "e\u{0301}🦊".as_bytes());
    assert_eq!(input.state().len, 3);
    input.delete();
    assert_eq!(input.password(), "e\u{0301}".as_bytes());
    assert_eq!(&input.buffer[3..7], &[0; 4]);
    input.delete();
    assert_eq!(input.password(), b"e");
    assert_eq!(&input.buffer[1..3], &[0; 2]);
    input.type_char('x');
    assert_eq!(input.password(), b"ex");
    assert_eq!(input.buffer[2], 0);
}

#[test]
fn both_layouts_keep_all_printable_ascii() {
    for locale in [Locale::Us, Locale::Swedish] {
        let mut observed = [false; 95];
        for mode in [Mode::Lower, Mode::Upper, Mode::Symbols] {
            let state = State {
                locale,
                mode,
                ..State::default()
            };
            for row in 0..ROW_COUNT {
                for column in 0..state.row_len(row) {
                    let label = state.label(state.action_at(row, column).unwrap());
                    let byte = match label {
                        Some(Label::Character(character)) if character.is_ascii() => {
                            character as u8
                        }
                        Some(Label::Text("Space")) => b' ',
                        _ => continue,
                    };
                    observed[usize::from(byte - b' ')] = true;
                }
            }
        }
        assert!(observed.iter().all(|&found| found));
    }
}
