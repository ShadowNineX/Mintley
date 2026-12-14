pub use mintley_api::native::keyboard::{
    CLOSED, LAYOUT_ERROR, Label, Locale, Mode, ROW_COUNT, SUBMITTED, State,
};

use mintley_api::native::keyboard::{COLUMNS, Key, MAX_PASSWORD_BYTES};

const MIN_PASSWORD_BYTES: usize = 8;

#[derive(Debug, Eq, PartialEq)]
pub enum Action {
    Editing,
    Cancel,
    Submit,
    SelectLayout(Locale),
}

pub struct Keyboard {
    state: State,
    buffer: [u8; MAX_PASSWORD_BYTES],
    bytes: usize,
    uppercase: bool,
}

impl Default for Keyboard {
    fn default() -> Self {
        Self::new(Locale::default())
    }
}

impl Keyboard {
    pub fn new(locale: Locale) -> Self {
        Self {
            state: State {
                locale,
                ..State::default()
            },
            buffer: [0; MAX_PASSWORD_BYTES],
            bytes: 0,
            uppercase: false,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn set_locale(&mut self, locale: Locale) {
        self.state.locale = locale;
        let focus = self.state.focus as usize;
        let row = focus / COLUMNS;
        let column = (focus % COLUMNS).min(self.state.row_len(row) - 1);
        self.state.focus = (row * COLUMNS + column) as i32;
    }

    /// The local wireless driver can read this after a successful submit.
    pub fn password(&self) -> &[u8] {
        &self.buffer[..self.bytes]
    }

    pub fn move_focus(&mut self, delta: i32) {
        let focus = self.state.focus as usize;
        let row = focus / COLUMNS;
        let column = (focus % COLUMNS) as i64;
        let next = (column + i64::from(delta)).rem_euclid(self.state.row_len(row) as i64);
        self.state.focus = (row * COLUMNS + next as usize) as i32;
    }

    pub fn move_row(&mut self, delta: i32) {
        let focus = self.state.focus as usize;
        let row =
            ((focus / COLUMNS) as i64 + i64::from(delta)).rem_euclid(ROW_COUNT as i64) as usize;
        let column = (focus % COLUMNS).min(self.state.row_len(row) - 1);
        self.state.focus = (row * COLUMNS + column) as i32;
    }

    pub fn type_char(&mut self, character: char) {
        let end = self.bytes + character.len_utf8();
        if !character.is_control() && end <= self.buffer.len() {
            character.encode_utf8(&mut self.buffer[self.bytes..end]);
            self.bytes = end;
            self.state.len += 1;
            self.state.invalid = false;
        }
    }

    pub fn delete(&mut self) {
        // A byte outside 0x80..=0xbf starts a UTF-8 scalar.
        if let Some(start) = self.buffer[..self.bytes]
            .iter()
            .rposition(|byte| !(0x80..=0xbf).contains(byte))
        {
            clear_bytes(&mut self.buffer[start..self.bytes]);
            self.bytes = start;
            self.state.len -= 1;
        }
        self.state.invalid = false;
    }

    pub fn select(&mut self) -> Option<Action> {
        self.activate(self.state.focus)
    }

    pub fn activate(&mut self, action: i32) -> Option<Action> {
        let key = self.state.key(action)?;
        self.state.focus = action;
        match key {
            Key::Character(character) => self.type_char(character),
            Key::Shift => {
                self.uppercase = !self.uppercase;
                if self.state.mode != Mode::Symbols {
                    self.state.mode = self.alphabet();
                }
            }
            Key::Symbols => {
                self.state.mode = if self.state.mode == Mode::Symbols {
                    self.alphabet()
                } else {
                    Mode::Symbols
                };
            }
            Key::Delete => self.delete(),
            Key::Cancel => return Some(Action::Cancel),
            Key::Connect if self.bytes >= MIN_PASSWORD_BYTES => return Some(Action::Submit),
            Key::Connect => self.state.invalid = true,
            Key::Layout => {
                return Some(Action::SelectLayout(match self.state.locale {
                    Locale::Us => Locale::Swedish,
                    Locale::Swedish => Locale::Us,
                }));
            }
        }
        Some(Action::Editing)
    }

    fn alphabet(&self) -> Mode {
        if self.uppercase {
            Mode::Upper
        } else {
            Mode::Lower
        }
    }
}

impl Drop for Keyboard {
    fn drop(&mut self) {
        clear_bytes(&mut self.buffer);
    }
}

fn clear_bytes(bytes: &mut [u8]) {
    for byte in bytes {
        // Keep the zeroing even when the previous password bytes become unreachable.
        unsafe { core::ptr::write_volatile(byte, 0) };
    }
}

#[cfg(test)]
#[path = "../../tests/os/core/keyboard.rs"]
mod tests;
