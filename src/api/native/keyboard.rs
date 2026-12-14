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
pub const LAYOUT_ERROR: &str = "MINTLEY KEYBOARD LAYOUT ERROR";

// Every layout uses the same action ID stride, even for shorter rows.
pub const COLUMNS: usize = 12;
pub const MAX_PASSWORD_BYTES: usize = 63;
pub(super) const STATE_PREFIX: &str = "MINTLEY KEYBOARD ";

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

    pub fn key(&self, action: i32) -> Option<Key> {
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
pub enum Key {
    Character(char),
    Shift,
    Symbols,
    Delete,
    Cancel,
    Connect,
    Layout,
}
