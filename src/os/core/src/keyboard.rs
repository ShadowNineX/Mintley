use core::fmt::{self, Display};

const US_LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];
const SWEDISH_LETTERS: [&str; 4] = ["1234567890", "qwertyuiopå", "asdfghjklöä", "zxcvbnm"];
const SYMBOLS: [&str; 4] = ["!@#$%^&*()", "-_+=[]{}\\|", ";:'\",.<>/?", "`~"];
const SPECIAL: [Key; 7] = [
    Key::Shift,
    Key::Symbols,
    Key::Character(' '),
    Key::Delete,
    Key::Cancel,
    Key::Connect,
    Key::Layout,
];

pub const ROW_COUNT: usize = US_LETTERS.len() + 1;
pub const CLOSED: &str = "MINTLEY KEYBOARD CLOSED";
pub const SUBMITTED: &str = "MINTLEY KEYBOARD SUBMITTED";

// Every layout uses the same action ID stride, even for shorter rows.
const COLUMNS: usize = 12;
const MIN_PASSWORD_BYTES: usize = 8;
const MAX_PASSWORD_BYTES: usize = 63;
const STATE_PREFIX: &str = "MINTLEY KEYBOARD ";

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Locale {
    #[default]
    Us,
    Swedish,
}

impl Locale {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Us => "us",
            Self::Swedish => "sv",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Us => "US",
            Self::Swedish => "Svenska",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        match code {
            "us" => Some(Self::Us),
            "sv" => Some(Self::Swedish),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Lower,
    Upper,
    Symbols,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Label {
    Text(&'static str),
    Character(char),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct State {
    pub focus: i32,
    pub mode: Mode,
    pub len: usize,
    pub invalid: bool,
    pub locale: Locale,
}

impl Default for State {
    fn default() -> Self {
        Self {
            focus: COLUMNS as i32,
            mode: Mode::Lower,
            len: 0,
            invalid: false,
            locale: Locale::default(),
        }
    }
}

impl State {
    fn rows(&self) -> &[&'static str; 4] {
        match self.mode {
            Mode::Symbols => &SYMBOLS,
            Mode::Lower | Mode::Upper => match self.locale {
                Locale::Us => &US_LETTERS,
                Locale::Swedish => &SWEDISH_LETTERS,
            },
        }
    }

    pub fn row_len(&self, row: usize) -> usize {
        if row == ROW_COUNT - 1 {
            SPECIAL.len()
        } else {
            self.rows().get(row).map_or(0, |row| row.chars().count())
        }
    }

    pub fn action_at(&self, row: usize, column: usize) -> Option<i32> {
        (column < self.row_len(row)).then(|| (row * COLUMNS + column) as i32)
    }

    fn key(&self, action: i32) -> Option<Key> {
        let action = usize::try_from(action).ok()?;
        let (row, column) = (action / COLUMNS, action % COLUMNS);
        if row == ROW_COUNT - 1 {
            return SPECIAL.get(column).copied();
        }
        let character = self.rows().get(row)?.chars().nth(column)?;
        Some(Key::Character(if self.mode == Mode::Upper {
            // All alphabet keys in these layouts have single-scalar uppercase pairs.
            character.to_uppercase().next()?
        } else {
            character
        }))
    }

    pub fn label(&self, action: i32) -> Option<Label> {
        Some(match self.key(action)? {
            Key::Character(' ') => Label::Text("Space"),
            Key::Character(character) => Label::Character(character),
            Key::Symbols if self.mode == Mode::Symbols => Label::Text("ABC"),
            Key::Symbols => Label::Text("Symbols"),
            Key::Shift if self.mode == Mode::Upper => Label::Text("Lowercase"),
            Key::Shift => Label::Text("Shift"),
            Key::Delete => Label::Text("Delete"),
            Key::Cancel => Label::Text("Cancel"),
            Key::Connect => Label::Text("Connect"),
            Key::Layout => Label::Text(self.locale.label()),
        })
    }

    pub fn from_line(line: &str) -> Option<Self> {
        let mut fields = line
            .trim()
            .strip_prefix(STATE_PREFIX)?
            .split_ascii_whitespace();
        let focus = fields.next()?.parse().ok()?;
        let mode = match fields.next()? {
            "lower" => Mode::Lower,
            "upper" => Mode::Upper,
            "symbols" => Mode::Symbols,
            _ => return None,
        };
        let len = fields.next()?.parse().ok()?;
        let invalid = match fields.next()? {
            "0" => false,
            "1" => true,
            _ => return None,
        };
        let locale = Locale::from_code(fields.next()?)?;
        let state = Self {
            focus,
            mode,
            len,
            invalid,
            locale,
        };
        (len <= MAX_PASSWORD_BYTES && state.key(focus).is_some() && fields.next().is_none())
            .then_some(state)
    }
}

impl Display for State {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mode = match self.mode {
            Mode::Lower => "lower",
            Mode::Upper => "upper",
            Mode::Symbols => "symbols",
        };
        write!(
            out,
            "{STATE_PREFIX}{} {mode} {} {} {}",
            self.focus,
            self.len,
            u8::from(self.invalid),
            self.locale.code()
        )
    }
}

#[derive(Clone, Copy)]
enum Key {
    Character(char),
    Shift,
    Symbols,
    Delete,
    Cancel,
    Connect,
    Layout,
}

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
        let column = focus % COLUMNS;
        let index = (0..row).map(|row| self.state.row_len(row)).sum::<usize>() + column;
        let count = (0..ROW_COUNT)
            .map(|row| self.state.row_len(row))
            .sum::<usize>();
        let mut target = (index as i64 + i64::from(delta)).rem_euclid(count as i64) as usize;
        for row in 0..ROW_COUNT {
            let len = self.state.row_len(row);
            if target < len {
                self.state.focus = (row * COLUMNS + target) as i32;
                break;
            }
            target -= len;
        }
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
#[path = "../../../../tests/os/core/keyboard.rs"]
mod tests;
