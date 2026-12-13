use std::{cell::RefCell, collections::VecDeque, rc::Rc};

use minifb::{InputCallback, Key};
use mintley_core::{
    navigation::NavigationInput as Shortcut,
    touch::{Chord, Zone},
};

const KEYS: [(Key, char, Shortcut); 16] = [
    (Key::Key1, '1', Shortcut::Touch(Zone::Left)),
    (Key::Key2, '2', Shortcut::Touch(Zone::Center)),
    (Key::Key3, '3', Shortcut::Touch(Zone::Right)),
    (Key::S, 's', Shortcut::Sleep),
    (Key::Escape, '\u{1b}', Shortcut::Back),
    (Key::N, 'n', Shortcut::Connectivity),
    (Key::Left, '\0', Shortcut::Move(-1)),
    (Key::Right, '\0', Shortcut::Move(1)),
    (Key::Tab, '\t', Shortcut::Move(1)),
    (Key::Up, '\0', Shortcut::Vertical(-1)),
    (Key::Down, '\0', Shortcut::Vertical(1)),
    (Key::PageUp, '\0', Shortcut::Page(-1)),
    (Key::PageDown, '\0', Shortcut::Page(1)),
    (Key::Enter, '\r', Shortcut::Select),
    (Key::Backspace, '\u{8}', Shortcut::Delete),
    (Key::Delete, '\0', Shortcut::Delete),
];

const CHORD_KEYS: [(Key, Chord); 5] = [
    (Key::F1, Chord::LeftCenter),
    (Key::F2, Chord::CenterRight),
    (Key::F3, Chord::BothEnds),
    (Key::F4, Chord::All),
    (Key::B, Chord::BothEnds),
];

#[derive(Default)]
struct State {
    down: [bool; KEYS.len()],
    #[cfg(windows)]
    scan_seen: [bool; KEYS.len()],
    #[cfg(windows)]
    high_surrogate: Option<u32>,
    pending: VecDeque<Shortcut>,
    chord_keys_down: [bool; CHORD_KEYS.len()],
    chord: Option<Chord>,
    chord_changes: VecDeque<Option<Chord>>,
    typing: bool,
}

impl State {
    fn update_chord(&mut self) {
        let mask =
            CHORD_KEYS
                .iter()
                .zip(self.chord_keys_down)
                .fold(
                    0,
                    |mask, ((_, chord), down)| if down { mask | *chord as u8 } else { mask },
                );
        let chord = Chord::from_mask(mask);
        if self.chord != chord {
            self.chord = chord;
            self.chord_changes.push_back(chord);
        }
    }
}

#[derive(Clone, Default)]
pub struct Keyboard(Rc<RefCell<State>>);

impl Keyboard {
    pub fn set_typing(&self, typing: bool) {
        let mut state = self.0.borrow_mut();
        #[cfg(windows)]
        if typing != state.typing {
            state.high_surrogate = None;
        }
        if typing && !state.typing {
            state.chord_keys_down[CHORD_KEYS.len() - 1] = false;
            state.update_chord();
        }
        state.typing = typing;
    }

    pub fn next_chord(&self) -> Option<Option<Chord>> {
        self.0.borrow_mut().chord_changes.pop_front()
    }

    pub fn clear_chords(&self) {
        let mut state = self.0.borrow_mut();
        state.chord_changes.clear();
        state.chord_keys_down.fill(false);
        state.chord = None;
    }

    pub fn next(&self, focused: bool) -> Option<Shortcut> {
        let mut state = self.0.borrow_mut();
        if !focused {
            state.down.fill(false);
            state.pending.clear();
            #[cfg(windows)]
            {
                state.high_surrogate = None;
            }
        }
        #[cfg(windows)]
        state.scan_seen.fill(false);
        state.pending.pop_front()
    }
}

impl InputCallback for Keyboard {
    fn add_char(&mut self, codepoint: u32) {
        let mut state = self.0.borrow_mut();
        // minifb forwards Windows WM_CHAR as individual UTF-16 code units.
        #[cfg(windows)]
        let codepoint = match codepoint {
            0xd800..=0xdbff => {
                state.high_surrogate = state.typing.then_some(codepoint);
                return;
            }
            0xdc00..=0xdfff => {
                let Some(high) = state.high_surrogate.take() else {
                    return;
                };
                0x10000 + ((high - 0xd800) << 10) + (codepoint - 0xdc00)
            }
            scalar => {
                state.high_surrogate = None;
                scalar
            }
        };
        let Some(ch) = char::from_u32(codepoint) else {
            return;
        };
        if state.typing && !ch.is_control() {
            state.pending.push_back(Shortcut::Character(ch));
            return;
        }
        // Windows virtual keyboards can send WM_CHAR without a scancode.
        #[cfg(windows)]
        if let Some(index) = KEYS
            .iter()
            .position(|&(_, key, _)| key != '\0' && key == ch.to_ascii_lowercase())
            && !state.scan_seen[index]
            && !state.down[index]
        {
            state.pending.push_back(KEYS[index].2);
        }
    }

    fn set_key_state(&mut self, key: Key, down: bool) {
        if let Some(index) = CHORD_KEYS
            .iter()
            .position(|&(candidate, _)| candidate == key)
        {
            let mut state = self.0.borrow_mut();
            state.chord_keys_down[index] = down && (key != Key::B || !state.typing);
            state.update_chord();
        }
        if let Some(index) = KEYS.iter().position(|&(k, _, _)| k == key) {
            let mut state = self.0.borrow_mut();
            #[cfg(windows)]
            {
                state.scan_seen[index] = true;
            }
            let printable = !KEYS[index].1.is_control();
            if down && !state.down[index] && !(state.typing && printable) {
                state.pending.push_back(KEYS[index].2);
            }
            state.down[index] = down;
        }
    }
}

#[cfg(test)]
mod tests {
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
}
