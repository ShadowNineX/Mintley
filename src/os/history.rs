//! Interactive editing shared by the USB and SSH terminals.
use std::collections::VecDeque;

const LIMIT: usize = 16;

#[derive(Default)]
pub struct History {
    lines: VecDeque<Vec<u8>>,
    // Distance from the live draft. One is the most recent submission.
    offset: usize,
    draft: Vec<u8>,
}

impl History {
    pub fn reset(&mut self) {
        self.offset = 0;
        self.draft.clear();
    }

    pub fn remember(&mut self, line: &[u8]) {
        self.reset();
        // Keep private commands and Wi-Fi join details out of recall.
        let mut words = line
            .split(u8::is_ascii_whitespace)
            .filter(|word| !word.is_empty());
        if line.first().is_none_or(u8::is_ascii_whitespace)
            || (words.next() == Some(b"wifi") && words.next() == Some(b"connect"))
            || self.lines.back().is_some_and(|last| last == line)
        {
            return;
        }
        if self.lines.len() == LIMIT {
            self.lines.pop_front();
        }
        self.lines.push_back(line.to_vec());
    }

    pub fn older(&mut self, line: &[u8]) -> Option<&[u8]> {
        if self.offset == self.lines.len() {
            return None;
        }
        if self.offset == 0 {
            self.draft.clear();
            self.draft.extend_from_slice(line);
        }
        self.offset += 1;
        Some(&self.lines[self.lines.len() - self.offset])
    }

    pub fn newer(&mut self) -> Option<&[u8]> {
        self.offset = self.offset.checked_sub(1)?;
        if self.offset == 0 {
            return Some(&self.draft);
        }
        Some(&self.lines[self.lines.len() - self.offset])
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Key {
    Older,
    Newer,
    Byte(u8),
    Ignore,
}

/// CSI and application-mode arrows can span several transport reads.
#[derive(Default)]
pub enum Escape {
    #[default]
    None,
    Prefix,
    Sequence,
}

impl Escape {
    pub fn feed(&mut self, byte: u8) -> Key {
        match (std::mem::take(self), byte) {
            (_, 27) => *self = Self::Prefix,
            (_, 0..=31) | (Self::None, _) => return Key::Byte(byte),
            (Self::Prefix, b'[' | b'O') => *self = Self::Sequence,
            (Self::Sequence, 0x20..=0x3f) => *self = Self::Sequence,
            (Self::Sequence, b'A') => return Key::Older,
            (Self::Sequence, b'B') => return Key::Newer,
            _ => {}
        }
        Key::Ignore
    }
}

#[cfg(test)]
#[path = "../../tests/os/history.rs"]
mod tests;
