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
mod tests {
    extern crate std;

    use super::*;

    #[test]
    fn focus_wraps_rows_and_skips_missing_keys() {
        let mut input = Keyboard::default();
        input.move_focus(-11);
        assert_eq!(input.state().focus, 54);
        input.move_focus(1);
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
}
